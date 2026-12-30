# The TeXinsitu kernel

`texinsitu` lays out TeX math as text cells, or writes it as MathML Core for a
browser. The Vim plugin keeps it running as a child process, and other programs
can do the same: one JSON request per line on stdin, one reply per line on
stdout, in order. `texinsitu --version` prints the release and the protocol
number.

## Requests

Lay out formulas you have already found:

```json
{"id": 1, "math": [{"tex": "x_i^2"}, {"tex": "\\frac ab", "display": true}]}
```

Or let the kernel find them in a document (`tex`, `markdown` or `cogitatum`):

```json
{"id": 2, "filetype": "markdown", "lines": ["Energy $E=mc^2$."]}
```

| Optional field | Meaning |
| --- | --- |
| `output` | `"cells"` (the default) or `"mathml"`. |
| `context` | TeX source whose definitions apply, such as a preamble. A Markdown or Cogitatum document does not use it. |
| `cells.script_letters` | Write variables in scripts as Unicode letters (`xᵢ`), and mark every script `sub` or `sup`, those included. Leave it off if you can draw smaller type. |
| `cells.wide` | East Asian Ambiguous characters take two cells. |
| `cells.overrides` | Cell widths as `[first, last, width]` codepoint ranges. |

## Replies

| Reply | When |
| --- | --- |
| `{"id", "layouts": [layout or null]}` | For `math`, one per formula in order. |
| `{"id", "formulas": [layout with its position]}` | For a document. Formulas that cannot be laid out are left out. |
| `{"id", "error": "…"}` | The request was malformed. `id` is null if it could not be read. |

Show the source where a layout is null or left out. A layout has a `width` in
cells and either `segments`, one row, or `rows`, several. Rows line up only in
a monospaced font with every segment at full size. A display layout also
reports its zero-based `baseline`: align that row with adjacent text.
For example, the bar of a three-row fraction is on row 1. Do not assume the
middle row: a radical or a single limit can make the grid asymmetric.

The kernel pairs scripts before laying them out. Writing `V^2_g` or `V_g^2`
gives the same layout. In `V_{g^2}` the square belongs to the index instead;
the inline view marks its scope and the display view gives it room below
the baseline.

With `"output": "mathml"`, a layout is `{"mathml": "<math …>…</math>"}`,
with `display="block"` for display math. The browser does the geometry; give
the page a math font such as Latin Modern Math or STIX Two Math. Spacing that
MathML would otherwise guess follows TeX: plain `(`, `[` and `|` keep their
size, a sign after an opening is tight, and `&=` in an alignment relates.

Each cell segment is `[text, kind]`:

| Kind | Text |
| --- | --- |
| `""` | Ordinary |
| `"sub"`, `"sup"` | A script Unicode cannot write; style it as you like. With `script_letters`, every script |
| `"rule"` | A drawn stroke: fraction bar, radical, brace or frame |

## Inside

Three layers, each knowing one thing:

| Layer | Knows |
| --- | --- |
| `tex`, `tree` | What the formula says: arguments, script pairs, styles, environments. One table gives every command's arity. |
| `layout`, `row`, `mathml` | Where things go: the cell grid, the one-row form, or MathML for a browser to place. |
| `glyph` | Which characters to use: symbols, math alphabets, script letters, cell widths. |

The writers read the same tree, so the cell grid and the MathML agree on what
belongs to what.

`symbols.tsv` and `ambiguous.tsv` are generated. To rebuild them, run
`python3 symbols.py` (needs TeX Live and `utftex`) and `python3 widths.py` in
this directory.

## Compatibility

Releases may add fields and segment kinds without changing the protocol
number. Ignore fields you do not know and draw unknown kinds as ordinary text.
The number changes only when an existing consumer would have to.
