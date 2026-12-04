# S-05 (Spike): code-fence language count (C-4)

Issue: #6. Throwaway code. Not part of the app workspace.

## Result

**Decision (C-4): (a). One highlighter for editor and preview: the
gpui-component 0.12 tree-sitter highlighter, with the bundled grammars plus
grammars that we register ourselves through `LanguageRegistry::register`.**
`syntect` + `two-face` is not needed.

- gpui-component alone gives **30** working languages (M-8 needs 40).
- With our own registrations: **46** in the recommended set, **49** if we
  also add the three large grammars (OCaml, F#, Julia).
- All grammar crates are MIT or Apache-2.0.
- Cost of the recommended set: about **+8.7 MB** in a compressed `.dmg`
  (P-10 budget: 40 MB for the whole app), +64 MB uncompressed on disk.
- `SyntaxHighlighter` is `Send` and gives the same result on a worker
  thread, so the preview can highlight on the background executor.

## What gpui-component 0.12 bundles

Feature `tree-sitter-languages` turns on 34 grammar features
(`tree-sitter-<name>`; `json` comes with `tree-sitter`). Registry names:
astro, bash, c, cmake, cpp, csharp, css, diff, ejs, elixir, erb, go,
graphql, html, java, javascript, jsdoc, json, kotlin, lua, make, markdown,
markdown_inline, php, proto, python, ruby, rust, scala, sql, svelte, swift,
toml, tsx, typescript, yaml, zig (+ `text`).

Problems found in `src/highlighter/languages.rs`:

- **Empty highlight query** for `swift`, `csharp`, `cmake`, `proto` and
  `graphql`: the grammar parses, but nothing gets a color.
- `cpp` uses only the C++ query, without the C base query (5 spans on the
  sample). `tsx` uses only the TypeScript query, without the JS/JSX base (7
  spans).
- `jsdoc` and `markdown_inline` are injection-only. `ejs`/`erb` are
  templates. So the real count of fence languages is lower than the name
  count: **30** work (counting tsx, ejs, erb), M-8 needs 40.
- gpui-component also has a `syntect` feature (with `two-face`), but it is
  used only when `tree-sitter` is off. We need `tree-sitter` for Markdown
  source (C-2), so we cannot use it through gpui-component.

## What we tried

`src/main.rs`: register extra grammars (`src/extras.rs`), then for each
language highlight a short sample (`src/samples.rs`) with
`SyntaxHighlighter` and a resolver with the real theme rules (41 names,
dotted-prefix fallback). A language "works" when its query compiles, is not
empty, and gives 3 or more styled spans.

```
cargo run --release                       # table below (49 of 51)
cargo run --release -- aliases            # fence info strings
cargo run --release -- threads            # highlight on worker threads
cargo run --release --no-default-features --features bundled   # 30
cargo run --release --no-default-features --features bundled,extras  # 46
```

Extra grammars, added with `LanguageRegistry::register(name,
&LanguageConfig::new(name, LANGUAGE, vec![], HIGHLIGHTS_QUERY, "", ""))`:

- New: haskell, r, objc, dart, powershell, xml, nix, dockerfile, ini, scss,
  erlang, elm (feature `extras`); ocaml, julia, fsharp (feature `heavy`).
- Re-registered with the crate's own query: swift, csharp, cmake, proto.
- Re-registered with a fuller query: cpp (C++ + C query, 29 spans), tsx
  (TS + JSX + JS query, 33 spans). Same crates, no size cost.
- `queries/`: `highlights.scm` copied from the julia,
  dockerfile-updated and proto crates (MIT), which ship the file but no
  Rust constant.

Rejected crates:

| Crate | Why |
| --- | --- |
| tree-sitter-clojure 0.1.0 | Needs `tree-sitter` ^0.25; conflicts with 0.26 (`links`). |
| tree-sitter-perl 1.1.2 | No query in the package. |
| tree-sitter-groovy 0.1.2, tree-sitter-hcl 1.1.0 | No query in the package. |
| tree-sitter-graphql 0.1.0 (bundled) | No query in the package. Needs our own query. |
| tree-sitter-solidity 1.2.13 | Query does not compile (Neovim syntax). |

## Per-language result

Release build, this Mac (12 cores). "New highlighter" is
`SyntaxHighlighter::new` + parse + styles for a 3–5 line sample. "Reused"
is the same highlighter given new text.

| Language | Grammar + query | Styled spans | New highlighter | Reused | Works |
| --- | --- | ---: | ---: | ---: | --- |
| json | bundled | 24 | 0.1 ms | 58 µs | yes |
| astro | bundled | 23 | 19.2 ms | 16133 µs | yes |
| bash | bundled | 20 | 2.3 ms | 35 µs | yes |
| c | bundled | 19 | 2.4 ms | 42 µs | yes |
| cmake | ours | 31 | 16.3 ms | 93 µs | yes |
| csharp | ours | 27 | 23.2 ms | 67 µs | yes |
| cpp | ours | 29 | 17.6 ms | 56 µs | yes |
| css | bundled | 34 | 0.3 ms | 46 µs | yes |
| diff | bundled | 10 | 0.0 ms | 18 µs | yes |
| ejs | bundled | 38 | 4.6 ms | 4402 µs | yes |
| elixir | bundled | 24 | 66.7 ms | 66 µs | yes |
| erb | bundled | 24 | 4.6 ms | 4238 µs | yes |
| go | bundled | 18 | 1.0 ms | 37 µs | yes |
| graphql | bundled | 1 | 0.1 ms | 23 µs | NO (empty) |
| html | bundled | 30 | 0.1 ms | 52 µs | yes |
| java | bundled | 24 | 3.6 ms | 51 µs | yes |
| javascript | bundled | 35 | 15.2 ms | 88 µs | yes |
| kotlin | bundled | 35 | 29.1 ms | 106 µs | yes |
| lua | bundled | 30 | 0.8 ms | 71 µs | yes |
| make | bundled | 15 | 1.6 ms | 35 µs | yes |
| markdown | bundled | 10 | 5.0 ms | 518 µs | yes |
| php | bundled | 32 | 21.1 ms | 110 µs | yes |
| proto | ours | 18 | 0.1 ms | 36 µs | yes |
| python | bundled | 25 | 3.1 ms | 58 µs | yes |
| ruby | bundled | 25 | 20.1 ms | 74 µs | yes |
| rust | bundled | 25 | 23.5 ms | 11013 µs | yes |
| scala | bundled | 24 | 26.4 ms | 68 µs | yes |
| sql | bundled | 23 | 20.9 ms | 47 µs | yes |
| svelte | bundled | 33 | 12.6 ms | 12253 µs | yes |
| swift | ours | 49 | 145.5 ms | 113 µs | yes |
| toml | bundled | 16 | 0.1 ms | 28 µs | yes |
| tsx | ours | 33 | 13.9 ms | 77 µs | yes |
| typescript | bundled | 36 | 36.6 ms | 74 µs | yes |
| yaml | bundled | 21 | 3.0 ms | 43 µs | yes |
| zig | bundled | 38 | 16.7 ms | 92 µs | yes |
| haskell | ours | 21 | 134.2 ms | 105 µs | yes |
| ocaml | ours | 40 | 28.7 ms | 90 µs | yes |
| r | ours | 39 | 6.3 ms | 75 µs | yes |
| objc | ours | 18 | 88.8 ms | 68 µs | yes |
| dart | ours | 39 | 44.6 ms | 114 µs | yes |
| powershell | ours | 16 | 1.6 ms | 60 µs | yes |
| xml | ours | 29 | 0.2 ms | 53 µs | yes |
| nix | ours | 28 | 1.6 ms | 97 µs | yes |
| julia | ours | 27 | 44.4 ms | 74 µs | yes |
| dockerfile | ours | 11 | 0.1 ms | 23 µs | yes |
| ini | ours | 11 | 0.0 ms | 17 µs | yes |
| scss | ours | 10 | 0.5 ms | 34 µs | yes |
| erlang | ours | 36 | 6.0 ms | 69 µs | yes |
| elm | ours | 23 | 0.5 ms | 52 µs | yes |
| fsharp | ours | 19 | 148.2 ms | 99 µs | yes |
| solidity | ours | 1 | 0.1 ms | 0 µs | NO (error: Query error at 90:58. Invalid syntax:) |

## Findings for the design

1. **`SyntaxHighlighter::new` compiles the query every time.** This costs
   up to 150 ms (swift, fsharp, haskell), 20–40 ms for many common
   languages. A reused highlighter takes under 0.2 ms for a small fence.
   So: keep **one highlighter per language** (a pool), and give it new
   text per fence. Do not create one per fence. Create (warm) it on the
   background executor the first time a language is seen, and show the
   fence plain until it is ready.
2. Languages with injections (astro, svelte, ejs, erb, rust, markdown) stay
   slow when reused (4–16 ms): gpui-component builds the injected layers
   again. Cache fence results by content (TDD §7.2 step 2 already does).
3. **Background thread:** `SyntaxHighlighter: Send`. 51 languages
   highlighted on worker threads give the same spans as on the main
   thread. The preview can use the same highlighter (and the same theme
   names) on the background executor. The editor uses it through our
   `InputHighlighter` (S-01). Colors are then the same in both views.
4. **Aliases.** gpui-component's own lookup knows few aliases and is case
   sensitive (`Python`, `JSON`, `Dockerfile` fail; `jsx`, `shell`, `zsh`,
   `console`, `golang`, `h`, `cc`, `ps1`, `hs`, `ml` fail). We need our own
   map from the fence info string (first word, lower case, strip `{.` ) to
   a registry name. `extras::fence_language` is a first version; all 49
   test aliases resolve with it, except `pl` (no Perl), `hcl`, `vue`.
5. Theme names: grammar queries use many names (`keyword.function`,
   `variable.builtin`, ...). The theme falls back by dotted prefix, so most
   get a color. Names with no prefix match (for example `spell`, `none`)
   get no color, which is correct.

## Cost

Variants of this spike binary (release, stripped; the spike links almost
no gpui UI code, so the base is small). `.dmg` is `hdiutil -format UDZO`
of the binary alone.

| Variant | Languages | Binary | `.dmg` | `.dmg` delta |
| --- | ---: | ---: | ---: | ---: |
| `tree-sitter` only (json) | 1 | 3.8 MB | 1.9 MB | – |
| + bundled (`tree-sitter-languages`) | 30 | 54.3 MB | 8.3 MB | +6.4 MB |
| + `extras` (recommended) | 46 | 68.2 MB | 10.7 MB | +8.7 MB |
| + `heavy` (ocaml, julia, fsharp) | 49 | 91.4 MB | 13.3 MB | +11.4 MB |

Largest grammars (static library size): fsharp 13.6 MB, sql
(tree-sitter-sequel) 12.8 MB, ocaml 12.3 MB, julia 6.1 MB, kotlin 5.6 MB,
csharp 5.1 MB, objc 5.1 MB, swift 4.0 MB. Grammar tables compress well
(about 10:1).

Build time: all grammar crates from clean, release, 12 jobs: about 130 s
CPU in total (largest 5 s each: fsharp, ocaml, sql, julia), about 10 s
wall time (the build of gpui-component after them took 22 s). Only on a
clean build; the crates do not rebuild on our code changes.

## Licenses

All grammar crates: MIT, except tree-sitter-elixir and tree-sitter-ini
(Apache-2.0); astro-next and svelte-next are MIT or Apache-2.0;
tree-sitter-graphql has an MIT `LICENSE` file but no `license` field
(cargo-deny needs a clarification for it). No other new crates. The
copied query files are MIT (from the same crates).

## For the app (M-8)

- Turn on gpui-component's grammar features one by one (not
  `tree-sitter-languages`), to choose the set.
- Add a `sprig-highlight` module (or in `sprig-ui`) that registers the
  extra grammars and fixed queries at start, before the first highlighter.
- Recommended v1.0 set: the 46 of the `extras` variant. Add OCaml, F#,
  Julia only if users ask (+2.7 MB `.dmg`). Follow-ups: our own GraphQL
  query; Perl, HCL, Vue, Clojure when a usable crate exists.
- Pool of highlighters per language, warmed on the background executor.
