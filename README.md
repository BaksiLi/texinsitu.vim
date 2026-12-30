# TeXinsitu.vim

**Read mathematics. Edit TeX. In the same place.**

TeXinsitu renders formulas inside TeX, Markdown and Cogitatum buffers. Move
the cursor into a formula and its source returns; move out and it is typeset
again. A display equation opens as a whole block.
[Try it in the browser](https://texinsitu.baksili.codes).

![The cursor enters an inline formula, then an equation block. Each shows its source while the other formulas stay typeset.](doc/demo.gif)

*Captured from terminal Vim. The passage is [examples/demo.tex](examples/demo.tex).*

- **The buffer stays TeX.** Search, yank, undo and save see only your source.
- **It is text, not images.** Everything is Unicode in ordinary cells, so it
  works over SSH and inside tmux or Zellij.
- **Structure before symbols.** `V_g^2` and `V^2_g` look the same; `V_{g^2}`
  does not, even without colour.
- **No guessing.** A formula that is unfinished or unsupported stays source.

## Install

Vim 9.0.0121+ or MacVim, with `+textprop`, `+conceal` and `+job`. Neovim is
not supported.

With vim-plug:

```vim
Plug 'BaksiLi/texinsitu.vim', {'do': ':TexInsituInstall'}
```

With Vim's native packages, clone and then run `:TexInsituInstall`, again
after each update:

```sh
git clone https://github.com/BaksiLi/texinsitu.vim.git ~/.vim/pack/plugins/start/texinsitu.vim
```

`:TexInsituInstall` downloads a prebuilt kernel and checks its SHA-256. There
are builds for macOS and Linux (arm64, x86-64) and Windows (x86-64). Restart
Vim to use a new kernel. For any other platform, or an unreleased checkout,
build it with Rust:

```sh
cargo build --release --locked --manifest-path kernel/Cargo.toml
```

## Use

Open a file; rendering is automatic. `:TexInsituToggle` switches the buffer to
plain source and back. No keys are mapped.

Your `\newcommand` and `\DeclareMathOperator` definitions are read from the
document and, with [VimTeX](https://github.com/lervag/vimtex), from the main
file of a multi-file project. `siunitx` quantities work too.

Filetypes, highlight groups and the rest are in `:help texinsitu`.

## Typography

| TeX | In the line |
| --- | --- |
| `x_i^2+y_{10}` | xᵢ²+y₁₀ |
| `e^{-x^2/2}` | e⁽−x²/2⁾ |
| `\sqrt{LC}` | √(LC) |
| `\SI{125}{nm}` | 125 nm |

Terminals tell subscripts from superscripts by colour, and use Unicode's small
letters where they exist. A GUI uses italics and underlining. The
[specimen sheet](examples/specimens.md) shows how your font copes; DejaVu Sans
Mono is a good choice if brackets or indices look uneven.

We follow published conventions where a text cell allows it:

| Reference | Used for |
| --- | --- |
| [Unicode TR #25](https://www.unicode.org/reports/tr25/) | Mathematical characters, such as `−` for minus |
| [UAX #11](https://www.unicode.org/reports/tr11/) | Cell widths, including `'ambiwidth'` |
| [UAX #14](https://www.unicode.org/reports/tr14/) | Punctuation that must not start a line |
| [SI Brochure](https://www.bipm.org/en/publications/si-brochure) | Spacing of units: `125 nm`, but `64°` |
| ISO 80000-2 | A deliberate exception: variables stay upright, because terminal fonts often lack mathematical italics |

One limit is Vim's own: lines wrap at the width of the hidden source, so a
long formula can leave a short or empty screen row.

## Development

Vim Script handles editing and redrawing. Layout belongs to a small resident
[Rust kernel](kernel/README.md) that caches each formula and can also write
MathML. The [playground](https://texinsitu.baksili.codes)
([source](site/README.md)) runs that same kernel in WebAssembly.

```sh
sh tests/run.sh
python3 tests/benchmark.py --runs 7 --vim vim --memory
```

On an M2 Pro, v0.1.1 opened and painted a document of 700 formulas in 83 ms
and entered or left one in 5.9 ms (terminal Vim, median of seven runs).

## Thanks

[UniTeX](https://github.com/kokic/UniTeX) for aliases and test cases,
[libtexprintf](https://github.com/bartp5/libtexprintf) and
[TexFont](https://theblazehen.github.io/texfont/) for layout ideas.
[MIT](LICENSE), with [third-party notices](THIRD_PARTY.md).

## Related

[MdToc.vim](https://github.com/BaksiLi/mdtoc.vim) writes Markdown tables of contents,
[WebPreview.vim](https://github.com/BaksiLi/webpreview.vim) previews Markdown and LaTeX in the browser, and
[TeXinsitu.vim](https://github.com/BaksiLi/texinsitu.vim) renders TeX math inside Vim. Each works on its own.
They grew out of [Onesimus Vim](https://github.com/BaksiLi/Onesimus), a Vim distribution for scientific writing.
