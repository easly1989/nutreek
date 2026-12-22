# Check 2: askama reproduces the DOM

**Verdict: yes, with four filters of ours.** askama escapes for HTML only; `html/template` escapes by context.

## Evidence
- `python3 rust/compare.py`: 290 Today pages of two synthetic databases, no difference in the DOM.
- `go test ./oracle/escape` counts the escapers `html/template` puts in **every** template of the app and fails if one has no fixture. Ten kinds of place are in use, about 3000 values; no value is left unescaped.
- `cargo test -p nutreek-web --test escape`: hostile values (quotes, tags, `javascript:`, U+2028, NUL, broken percent escapes...) in all ten contexts give what Go gives after decoding character references, and never a raw `<`, `>` or quote.

## What P11 must do
- Use the filters of `nutreek-web/src/escape.rs`:

| Place | Go template | askama |
|---|---|---|
| text, textarea, attribute | `{{.X}}` | `{{ x }}` |
| a whole URL in `href`, `src`, `action` | `{{.X}}` | `{{ x\|url }}`: refuses `javascript:` and other schemes |
| a piece of a path | `/x/{{.X}}` | `{{ x\|url_path }}` |
| after `?` | `?q={{.X}}` | `{{ x\|url_query }}` |
| `style` value | `{{.X}}` | `{{ x\|css }}` |
| a value in `<script>` | `{{.X}}` | `{{ x\|js\|safe }}` |
| a value in an `on...` attribute | `{{.X}}` | `{{ x\|js }}` |
| inside quotes in a `<script>` | `"{{.X}}"` | `{{ x }}`, **integers only** |

- A URL attribute is what Go takes for one: the HTML ones, also after `data-`, and any with `src`, `uri` or `url` in the name. `hx-get`, `hx-post` and the like are **text** to Go: `{{ x }}`, and the handler encodes the parts of the address.
- Inside quotes in a script there is no filter for text. The app has one such place, the id in `recipe_edit.html`; the Go test fails if another appears. For text use `{{ x\|js\|safe }}` without quotes.

- askama does not know the context: a forgotten filter compiles. It matters most for `ReleaseURL` (admin panel, update page), which comes from a remote list. P11 needs a check that every value in a URL attribute, `style` or `<script>` has its filter.
- `data-one` (dashboard, shopping list) is an accident of Go: it takes the name for an `on...` handler and writes the text **with quotes**. The port copies it.
- Compare the JSON of the charts by value: Go writes `70`, serde `70.0`.

## Deviations
None to decide. Not visible in a page: other character references (`&#38;` for `&amp;`), a NUL in text kept instead of U+FFFD, and `css` refuses every backslash.

Only CI can prove the arm64 half. These notes were written on Windows, amd64, MSVC, without Docker.
