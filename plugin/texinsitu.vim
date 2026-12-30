" texinsitu.vim: TeX math rendered in place in TeX, Markdown and Cogitatum.
if exists('g:loaded_texinsitu')
  finish
endif
let g:loaded_texinsitu = 1

if !has('patch-9.0.0121') || !has('textprop') || !has('conceal')
      \ || !has('job') || !has('channel') || !has('timers')
  finish
endif

let g:texinsitu_filetypes = get(g:, 'texinsitu_filetypes', ['tex', 'markdown', 'cogitatum'])

command! -bar TexInsituToggle call texinsitu#toggle()
command! -bar TexInsituInstall call texinsitu#install#run()

" A group's foreground as highlight arguments, for groups that keep its colour.
" With a second group, true colour borrows one third from it.
function! s:Colours(group, ...) abort
  let l:id = synIDtrans(hlID(a:group))
  let l:colours = ''
  for [l:key, l:mode, l:what] in [['guifg', 'gui', 'fg#'], ['ctermfg', 'cterm', 'fg']]
    let l:value = synIDattr(l:id, l:what, l:mode)
    let l:other = a:0 ? synIDattr(synIDtrans(hlID(a:1)), l:what, l:mode) : ''
    if l:value[0] ==# '#' && l:other[0] ==# '#'
      let l:value = '#'.join(map([1, 3, 5], {_, i -> printf('%02x',
            \ (2 * str2nr(l:value[i : i + 1], 16) + str2nr(l:other[i : i + 1], 16)) / 3)}), '')
    endif
    if !empty(l:value) | let l:colours .= ' '.l:key.'='.l:value | endif
  endfor
  return l:colours
endfunction

function! s:Highlights() abort
  " Bring the formula closer to prose, then tint both script colours with
  " the same amount of it. Light and dark would suggest a false hierarchy.
  execute 'highlight default TexInsitu gui=NONE cterm=NONE'.s:Colours('Special', 'Normal')
  let l:base = s:Colours('TexInsitu')
  " A scheme can distinguish RGB colours but reuse a terminal palette index.
  let l:mode = &termguicolors ? 'gui' : 'cterm'
  let l:inks = map(['TexInsitu', 'Identifier', 'Constant'],
        \ {_, name -> synIDattr(synIDtrans(hlID(name)), 'fg', l:mode)})
  if has('gui_running') || index(l:inks, '') >= 0 || len(uniq(sort(l:inks))) < 3
    execute 'highlight default TexInsituSub gui=italic,underline cterm=underline'.l:base
    execute 'highlight default TexInsituSup gui=italic cterm=bold'.l:base
  else
    execute 'highlight default TexInsituSub gui=NONE cterm=NONE'.s:Colours('Identifier', 'TexInsitu')
    execute 'highlight default TexInsituSup gui=NONE cterm=NONE'.s:Colours('Constant', 'TexInsitu')
  endif
  " Drawn strokes (fraction bars, radicals, frames) recede to the comment
  " colour, without its italic, so the symbols they arrange stand out.
  execute 'highlight default TexInsituRule gui=NONE cterm=NONE'.s:Colours('Comment')
endfunction

function! s:Wanted() abort
  return index(g:texinsitu_filetypes, &l:filetype) >= 0 || exists('b:texinsitu')
endfunction

function! s:Reset() abort
  call texinsitu#clear(str2nr(expand('<abuf>')))
  call texinsitu#enter()
endfunction

call s:Highlights()

augroup texinsitu
  autocmd!
  " Reading or reloading a file sets its filetype again, so FileType covers both.
  autocmd FileType * if s:Wanted() | call s:Reset() | endif
  " The syntax reload needs nested Syntax events; its function guards reentry.
  autocmd Syntax * ++nested if !empty(get(b:, 'texinsitu', {})) | call texinsitu#syntax() | endif
  autocmd BufWinEnter,WinEnter * if s:Wanted() | call texinsitu#enter() | endif
  autocmd BufWinLeave * if exists('w:texinsitu_matches') | call texinsitu#leave() | endif
  autocmd CursorMoved,CursorMovedI,ModeChanged,VimResized,WinNew,WinClosed *
        \ if exists('b:texinsitu') | call texinsitu#paint(bufnr('%')) | endif
  if exists('##WinResized')
    autocmd WinResized * if exists('b:texinsitu') | call texinsitu#paint(bufnr('%')) | endif
  endif
  autocmd OptionSet wrap,linebreak,breakindent,breakindentopt,showbreak,breakat,tabstop,number,relativenumber,numberwidth,signcolumn,foldcolumn
        \ if exists('b:texinsitu') | call texinsitu#paint(bufnr('%')) | endif
  autocmd OptionSet ambiwidth call texinsitu#relayout()
  autocmd TextChanged,InsertLeave * if exists('b:texinsitu') | call texinsitu#schedule(bufnr('%')) | endif
  autocmd BufUnload * if !empty(getbufvar(str2nr(expand('<abuf>')), 'texinsitu'))
        \ | call texinsitu#clear(str2nr(expand('<abuf>'))) | endif
  autocmd ColorScheme * call s:Highlights()
augroup END
