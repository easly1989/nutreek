//! R-33 of specs/integrations.md: the recipe that a web page describes for the search engines
//! (schema.org/Recipe in JSON-LD).

use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Map, Value};

use crate::float::go_int;
use crate::text::{from_bytes, same_fold};
use crate::{html, json};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recipe {
    pub name: String,
    pub description: String,
    /// 0 when the page does not say it. A page can write a negative one: use it only above 0.
    pub servings: i64,
    /// As the page writes them: "200 g di farina 00".
    pub ingredients: Vec<String>,
}

/// The first recipe of the page.
pub fn parse(page: &[u8]) -> Option<Recipe> {
    static BLOCK: LazyLock<Regex> = LazyLock::new(|| {
        const S: &str = r"[\t\n\f\r ]*";
        let block = format!(
            r#"(?is)<script[^>]*type{S}={S}["']application/ld\+json["'][^>]*>(.*?)</script>"#
        );
        Regex::new(&block).unwrap()
    });
    let page = from_bytes(page);
    BLOCK.captures_iter(&page).find_map(|block| {
        let text = block[1].trim();
        // Some sites escape the block as if it were text of the page.
        let node = json::parse(text).or_else(|| json::parse(&html::unescape(text)))?;
        find(&node).map(read)
    })
}

/// The first node of type `Recipe`, also inside lists and `@graph`.
fn find(node: &Value) -> Option<&Map<String, Value>> {
    match node {
        Value::Object(fields) => {
            if fields.get("@type").is_some_and(is_recipe) {
                return Some(fields);
            }
            find(fields.get("@graph")?)
        }
        Value::Array(nodes) => nodes.iter().find_map(find),
        _ => None,
    }
}

fn is_recipe(kind: &Value) -> bool {
    one_or_many(kind)
        .iter()
        .any(|k| k.as_str().is_some_and(|k| same_fold(k, "Recipe")))
}

fn one_or_many(v: &Value) -> &[Value] {
    match v {
        Value::Array(many) => many,
        one => std::slice::from_ref(one),
    }
}

fn read(recipe: &Map<String, Value>) -> Recipe {
    // The texts of a field, trimmed, without the empty ones.
    let texts = |name: &str| {
        let values = recipe.get(name).map_or(&[][..], one_or_many);
        let texts = values.iter().filter_map(Value::as_str).map(str::trim);
        texts
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    let first = |name| texts(name).into_iter().next().unwrap_or_default();
    let mut ingredients = texts("recipeIngredient");
    if ingredients.is_empty() {
        ingredients = texts("ingredients"); // the old name of the field
    }
    Recipe {
        name: first("name"),
        description: first("description"),
        servings: recipe.get("recipeYield").map_or(0, servings),
        ingredients,
    }
}

/// A number, a text with one ("4 servings") or a list of them.
fn servings(v: &Value) -> i64 {
    match v {
        Value::Number(n) => n.as_f64().map_or(0, go_int),
        Value::String(s) => {
            let digits = s.trim_start_matches(|c: char| !c.is_ascii_digit());
            let end = digits.find(|c: char| !c.is_ascii_digit());
            digits[..end.unwrap_or(digits.len())].parse().unwrap_or(0)
        }
        Value::Array(many) => many.iter().map(servings).find(|n| *n > 0).unwrap_or(0),
        _ => 0,
    }
}
