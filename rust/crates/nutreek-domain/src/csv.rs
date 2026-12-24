//! CSV as Go's `encoding/csv` writes and reads it (specs/formats.md).

/// A row with its end of line. A field is quoted when it has to be.
pub fn write_row<S: AsRef<str>>(out: &mut String, fields: &[S]) {
    for (i, field) in fields.iter().map(AsRef::as_ref).enumerate() {
        if i > 0 {
            out.push(',');
        }
        let quoted = field == "\\."
            || field.contains([',', '"', '\r', '\n'])
            || field.starts_with(char::is_whitespace);
        if quoted {
            out.push('"');
            out.push_str(&field.replace('"', "\"\""));
            out.push('"');
        } else {
            out.push_str(field);
        }
    }
    out.push('\n');
}

/// The rows of a file, empty lines left out. `None` when a quote is out of place or a row has not as
/// many fields as the first.
pub fn read(text: &str) -> Option<Vec<Vec<String>>> {
    // A line can end with CR LF, inside quotes too.
    let text = text.replace("\r\n", "\n");
    let mut rest = text.strip_suffix('\r').unwrap_or(&text);
    let mut rows: Vec<Vec<String>> = Vec::new();
    while !rest.is_empty() {
        if let Some(next) = rest.strip_prefix('\n') {
            rest = next;
            continue;
        }
        let mut row = Vec::new();
        loop {
            let (field, next) = match rest.strip_prefix('"') {
                Some(quoted) => read_quoted(quoted)?,
                None => {
                    let (field, next) = rest.split_at(rest.find([',', '\n']).unwrap_or(rest.len()));
                    if field.contains('"') {
                        return None;
                    }
                    (field.to_owned(), next)
                }
            };
            row.push(field);
            let Some(more) = next.strip_prefix(',') else {
                rest = next.strip_prefix('\n').unwrap_or(next);
                break;
            };
            rest = more;
        }
        if rows.first().is_some_and(|first| first.len() != row.len()) {
            return None;
        }
        rows.push(row);
    }
    Some(rows)
}

/// The field whose first quote is before `text`, and what follows its last one.
fn read_quoted(mut text: &str) -> Option<(String, &str)> {
    let mut field = String::new();
    loop {
        let (part, next) = text.split_once('"')?;
        field.push_str(part);
        if let Some(more) = next.strip_prefix('"') {
            field.push('"');
            text = more;
        } else if next.is_empty() || next.starts_with([',', '\n']) {
            return Some((field, next));
        } else {
            return None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_written_is_read_back() {
        let rows = [
            vec!["plain", "with space", "", "a,b"],
            vec!["say \"hi\"", "two\nlines", " space first", "\\."],
        ];
        let mut out = String::new();
        for row in &rows {
            write_row(&mut out, row);
        }
        let want = "plain,with space,,\"a,b\"\n\"say \"\"hi\"\"\",\"two\nlines\",\" space first\",\"\\.\"\n";
        assert_eq!(out, want);
        assert_eq!(read(&out).unwrap(), rows);
    }

    #[test]
    fn files_are_read_as_go_does() {
        let read = |text| read(text).map(|rows| format!("{rows:?}"));
        for (text, want) in [
            ("", Some("[]")),
            ("a,b\r\n\r\n\nc,d\r", Some(r#"[["a", "b"], ["c", "d"]]"#)),
            ("a,\n,b", Some(r#"[["a", ""], ["", "b"]]"#)),
            ("\"a\r\nb\",c", Some(r#"[["a\nb", "c"]]"#)),
            ("\"\",\"\"\"\"\n", Some(r#"[["", "\""]]"#)),
            // A row of another length, a quote inside a field, text after one, one never closed.
            ("a,b\nc", None),
            ("a\"b", None),
            ("\"a\"b", None),
            ("\"a", None),
        ] {
            assert_eq!(read(text).as_deref(), want, "{text:?}");
        }
    }
}
