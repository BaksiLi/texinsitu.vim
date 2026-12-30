"""Capture examples/demo.tex from a real terminal Vim, for doc/demo.gif.

    python3 examples/record.py

Needs Playwright with Chromium, ffmpeg, a Vim with +terminal and the built
kernel. Vim runs in its own terminal with no user configuration.
"""
import html
import json
import os
from pathlib import Path
import subprocess
import tempfile

from playwright.sync_api import sync_playwright

root = Path(__file__).resolve().parent.parent
WIDTH, HEIGHT = 66, 14

# The colours are Gruvbox's; the plugin derives its own from them.
INNER = r"""
set nocompatible encoding=utf-8 shortmess+=IF nomodeline
set laststatus=0 noruler noshowcmd noshowmode number numberwidth=3 scrolloff=0
set termguicolors background=dark showbreak=↳\  cursorline
syntax on
highlight clear
highlight Normal guifg=#ebdbb2 guibg=#282828
highlight LineNr guifg=#7c6f64
highlight CursorLineNr guifg=#fabd2f guibg=#3c3836 cterm=NONE
highlight CursorLine guibg=#3c3836 cterm=NONE
highlight Special guifg=#fe8019
highlight Identifier guifg=#83a598 cterm=NONE
highlight Constant guifg=#d3869b
highlight Comment guifg=#928374
highlight Statement guifg=#fb4934 cterm=NONE
highlight PreProc guifg=#8ec07c
highlight Type guifg=#fabd2f
highlight NonText guifg=#504945 cterm=NONE
highlight MatchParen guibg=NONE cterm=NONE
execute 'set runtimepath^='.fnameescape($DEMO_ROOT)
runtime plugin/texinsitu.vim
filetype on
let g:tex_flavor = 'latex'
let g:tex_conceal = ''
"""
OUTER = r"""
set nocompatible encoding=utf-8
let s:vim = term_start([v:progpath, '-Nu', $DEMO_WORK.'/inner.vim', '-i', 'NONE', '-n',
      \ $DEMO_ROOT.'/examples/demo.tex'],
      \ {'hidden': 1, 'term_rows': str2nr($DEMO_ROWS), 'term_cols': str2nr($DEMO_COLS)})
sleep 3
call term_wait(s:vim, 100)
let s:frames = []
for s:keys in json_decode($DEMO_KEYS)
  call term_sendkeys(s:vim, s:keys)
  sleep 800m
  call term_wait(s:vim, 100)
  call add(s:frames, {'cursor': term_getcursor(s:vim),
        \ 'rows': map(range(1, str2nr($DEMO_ROWS)), {_, y -> term_scrape(s:vim, y)})})
endfor
call writefile([json_encode(s:frames)], $DEMO_WORK.'/frames.json')
call term_sendkeys(s:vim, ":qa!\r")
call term_wait(s:vim, 300)
qall!
"""
STYLE = """
* { box-sizing: border-box; margin: 0 }
body { display: inline-flex; background: #282828 }
pre { position: relative; padding: 18px 20px; color: #ebdbb2; font: 15px/21px Menlo, 'DejaVu Sans Mono', monospace }
pre + pre { border-left: 1px solid #504945 }
.row { display: flex; height: 21px }
.row span { flex: none; width: 9.03px; white-space: pre }
.cursor { color: #282828 !important; background: #ebdbb2 !important }
"""


def capture(work, keys):
    (work / "inner.vim").write_text(INNER, encoding="utf-8")
    (work / "outer.vim").write_text(OUTER, encoding="utf-8")
    subprocess.run(
        [os.getenv("DEMO_VIM", "vim"), "-Nu", "NONE", "-i", "NONE", "-n", "-es", "-S", work / "outer.vim"],
        env=dict(os.environ, TERM="xterm-256color", DEMO_ROOT=str(root), DEMO_WORK=str(work),
                 DEMO_ROWS=str(HEIGHT), DEMO_COLS=str(WIDTH), DEMO_KEYS=json.dumps(keys)),
        stdin=subprocess.DEVNULL, check=True)
    return json.loads((work / "frames.json").read_text(encoding="utf-8"))


def draw(frame):
    line, column, _ = frame["cursor"]
    rows = []
    for y, row in enumerate(frame["rows"], 1):
        x, cells = 1, []
        for cell in row:
            cursor = ' class="cursor"' if (y, x) == (line, column) else ""
            cells.append(f'<span{cursor} style="color:{cell["fg"]};background:{cell["bg"]};'
                         f'width:{9.03 * cell["width"]}px">{html.escape(cell["chars"] or " ")}</span>')
            x += cell["width"]
        rows.append(f'<div class="row">{"".join(cells)}</div>')
    return f"<pre>{''.join(rows)}</pre>"


# Prose, an inline formula, the equation block, then inline again.
STOPS = [("1G0", 1.6), ("1G025l", 1.6), ("1G0", 0.8), ("4G0", 2.2), ("8G0", 1.2), ("8G016l", 1.6), ("9G0", 1.0)]

with tempfile.TemporaryDirectory() as folder, sync_playwright() as pw:
    work = Path(folder)
    frames = capture(work, [keys for keys, _ in STOPS])
    browser = pw.chromium.launch()
    page = browser.new_page(viewport={"width": 1400, "height": 500}, device_scale_factor=2)

    def shoot(pictures, path):
        page.set_content(f"<style>{STYLE}</style>" + "".join(map(draw, pictures)))
        page.locator("body").screenshot(path=path)

    listing = ""
    for i, (frame, (_, seconds)) in enumerate(zip(frames, STOPS)):
        shoot([frame], work / f"{i}.png")
        listing += f"file '{i}.png'\nduration {seconds}\n"
    (work / "frames.txt").write_text(listing + f"file '{i}.png'\n")
    browser.close()
    subprocess.run(
        ["ffmpeg", "-y", "-loglevel", "error", "-f", "concat", "-i", "frames.txt", "-vf",
         "fps=10,split[a][b];[a]palettegen[p];[b][p]paletteuse=dither=none", root / "doc/demo.gif"],
        cwd=work, check=True)
