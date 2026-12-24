//! The local copy of the OpenFoodFacts products. All searches are local.
//!
//! The import that fills it comes with the sync (P13).

use nutreek_domain::nutrition::Macros;
use nutreek_domain::off::unit_weight_g;
use rusqlite::{Connection, Row, params};

use crate::Result;
use crate::row::{all, first, macros, opt_number, words};

#[derive(Clone, Debug, PartialEq)]
pub struct Product {
    pub barcode: String,
    pub name: String,
    pub brand: String,
    /// The size of the pack: "150 g".
    pub quantity: String,
    pub per_100: Macros,
    /// The four numbers are known: the product can be imported.
    pub is_complete: bool,
    pub image_url: String,
    pub serving_g: Option<f64>,
    pub unit_weight_g: Option<f64>,
}

fn product(r: &Row<'_>) -> rusqlite::Result<Product> {
    let quantity: String = r.get(3)?;
    let per_100 = macros(r, 4)?;
    let numbers = [per_100.kcal, per_100.protein, per_100.carbs, per_100.fat];
    Ok(Product {
        barcode: r.get(0)?,
        name: r.get(1)?,
        brand: r.get(2)?,
        per_100,
        // Go stored a product with a number below 0 as complete (DV-67).
        is_complete: r.get::<_, bool>(8)? && numbers.iter().all(|v| *v >= 0.0),
        image_url: r.get(9)?,
        serving_g: opt_number(r, 10)?,
        unit_weight_g: unit_weight_g(&quantity),
        quantity,
    })
}

/// The products to import that have every word of `q`, or one that starts with it, in their name, brand
/// or size. The best match first; one of those that differ only in the barcode.
pub fn search(c: &Connection, q: &str, limit: u32) -> Result<Vec<Product>> {
    let words: Vec<_> = words(q).map(|w| format!("\"{w}\"*")).collect();
    if words.is_empty() {
        return Ok(Vec::new());
    }
    // SQLite takes the other columns from the row of min(rank). bm25 cannot run in an aggregate,
    // hence the materialized part.
    let sql = "WITH hits AS MATERIALIZED (
                   SELECT p.barcode, p.product_name, p.brands, p.quantity,
                          p.kcal_per_100, p.protein_per_100, p.carbs_per_100, p.fat_per_100,
                          p.has_full_nutrients, p.image_url, p.serving_g,
                          bm25(off_products_fts, 0.0, 1.0, 1.0, 0.5) AS rank
                   FROM off_products p JOIN off_products_fts fts ON fts.rowid = p.rowid
                   WHERE off_products_fts MATCH ? AND p.has_full_nutrients = 1
                       AND min(p.kcal_per_100, p.protein_per_100, p.carbs_per_100, p.fat_per_100) >= 0
               )
               SELECT barcode, product_name, brands, quantity,
                      kcal_per_100, protein_per_100, carbs_per_100, fat_per_100,
                      has_full_nutrients, image_url, serving_g, min(rank) AS rank
               FROM hits
               GROUP BY lower(product_name), brands, kcal_per_100, protein_per_100, carbs_per_100, fat_per_100
               ORDER BY rank LIMIT ?";
    all(c, sql, params![words.join(" "), limit], product)
}

pub fn by_barcode(c: &Connection, barcode: &str) -> Result<Option<Product>> {
    let sql = "SELECT barcode, product_name, brands, quantity,
                      kcal_per_100, protein_per_100, carbs_per_100, fat_per_100,
                      has_full_nutrients, image_url, serving_g FROM off_products WHERE barcode = ?";
    first(c, sql, [barcode], product)
}
