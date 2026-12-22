# Census of a Nutreek database

`census.sql` counts what a database holds and in which stored formats, without
showing its content. It answers OQ-02 and OQ-41 of the porting plan and feeds
the accepted-format lists of
[09-data-migration.md](../../docs/porting-plan/09-data-migration.md) (s6.2, s7, s9).

## Run it

Run it from a folder **outside any clone of this repository**: `copy.db`,
`census.txt` and `census-errors.txt` hold production data, and the two text files
are not gitignored.

Run it on a **copy**, never on the file the app is using. Use one of the app's
automatic backups as `copy.db`, or take a copy with SQLite (a plain file copy of
a live WAL database can miss the latest writes):

```bash
sqlite3 -readonly /path/to/nutreek.db ".backup copy.db"
```

Then, in the same folder, with the path of `census.sql` in your clone (forward
slashes on Windows too; same command in bash and PowerShell; SQLite CLI 3.38 or
newer):

```bash
sqlite3 -readonly copy.db ".output census.txt" ".read '/path/to/nutreek/oracle/census/census.sql'" 2> census-errors.txt
```

`-readonly` makes SQLite refuse every write to the file it opens. Each line of
`census.txt` is `section|item|count`.

`census-errors.txt` is empty on a database at migration 0057 (PowerShell 5.1
adds its own lines around the first error). An error such as `no such table`
means the copy has an older or different schema: keep the file with the result.
The other statements still run, but a statement that reads several tables (the
`time`, `unix` and most `format` lines) is lost as a whole.

## What the output can reveal

- Row counts per table, the goose version, SQLite version, results of
  `integrity_check` and `foreign_key_check` (names of the app's tables only).
- How many tables the migrations do not create, never their names.
- How many users have a role, a language, a passkey, TOTP, email codes, an OIDC
  link or an API token; duplicate emails, demo rows and whether VAPID keys exist.
- For each date and time column, the shapes of its values: digits become `9`,
  other characters `a`, except `- : . + =`, spaces and the ISO `T`/`Z`.
- For hashes and sealed secrets: the alphabet (hex, base32, base64) and the
  length; bcrypt version and cost. The length of a sealed store token tells the
  length of that token.
- For passkeys: which go-webauthn fields the stored JSON has (any other key is
  `other`) and the byte length of the ids.

With a handful of users the counts alone say who uses what (for example "one
user has a passkey"): read the file before sharing it.

## What it cannot reveal

`census.txt` holds no email, name, note, food, recipe, weight, address, URL, issuer, key, token,
hash or date value. `census-errors.txt` holds SQLite's own messages, which can
name a table: read it before sharing it.

It does not check that sealed values open (that needs `NUTREEK_SECRET_KEY`, plan
09 s7.2), that a passkey credential parses, the FTS index against its table
beyond what `integrity_check` covers, or schema drift inside a known table.
