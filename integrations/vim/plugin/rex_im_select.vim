" Run on the editor host. Rex routes remote requests to the input desktop.
if exists('g:loaded_rex_im_select') || (!has('nvim') && !has('job'))
  finish
endif
let g:loaded_rex_im_select = 1
let s:command = get(g:, 'rex_im_select_command', 'rex-im-select')
" A Rex pane takes priority over inherited SSH metadata. Custom commands
" can provide their own routing when no desktop is available.
if s:command ==# 'rex-im-select' && empty($REX_BLOCK)
  let s:over_ssh = exists('$SSH_CLIENT') || exists('$SSH_CONNECTION') || exists('$SSH_TTY')
  if exists('$REX_BLOCK') || s:over_ssh || !(has('mac') || has('win32'))
    finish
  endif
endif
if empty(s:command) || empty(exepath(s:command))
  finish
endif

let s:scope = printf('vim-%d-%d', getpid(), localtime())
let s:source = get(g:, 'rex_im_select_source', '')
let s:restore = get(g:, 'rex_im_select_restore', 1)
let s:busy = 0
let s:pending = ''
let s:warned = 0
let s:active = 0

function! s:Done(job, status, ...) abort
  let s:busy = 0
  if a:status != 0 && !s:warned
    let s:warned = 1
    echohl WarningMsg
    echomsg printf('%s failed. Check :!%s status and your Rex plugin.', s:command, shellescape(s:command, 1))
    echohl None
  endif
  call s:Dispatch()
endfunction

" Only one in-flight request. While it runs keep the most recent mode, so
" slow links cannot replay a backlog of stale transitions after fast typing.
function! s:Dispatch() abort
  if s:busy || empty(s:pending)
    return
  endif
  let l:action = s:pending
  let s:pending = ''
  " An editor can outlive an installation move. Resolve before launch.
  " Never replay a failed job that might have reached the desktop.
  let l:tool = exepath(s:command)
  if empty(l:tool)
    call s:Done(0, -1)
    return
  endif
  let l:args = [l:tool]
  if s:restore
    call extend(l:args, ['--scope', s:scope, l:action])
    if l:action !=# 'insert' && !empty(s:source)
      call add(l:args, s:source)
    endif
  else
    call extend(l:args, empty(s:source) ? ['ascii'] : ['set', s:source])
  endif
  let s:busy = 1
  try
    if has('nvim')
      let s:job = jobstart(l:args, {'stdin': 'null', 'on_exit': function('s:Done')})
      let l:failed = s:job <= 0
    else
      let s:job = job_start(l:args, {'in_io': 'null', 'out_io': 'null',
            \ 'err_io': 'null', 'exit_cb': function('s:Done')})
      let l:failed = job_status(s:job) ==# 'fail'
    endif
  catch /^Vim/
    " The tool can disappear after exepath(), e.g. during an upgrade.
    call s:Done(0, -1)
    return
  endtry
  if l:failed
    call s:Done(s:job, -1)
  endif
endfunction

function! s:Change(action, defer = 0) abort
  if !s:active || &buftype ==# 'terminal' || reg_executing() !=# ''
    return
  endif
  if !s:restore && a:action !=# 'normal'
    let s:pending = ''
    return
  endif
  let s:pending = a:action
  if a:defer && s:restore && !s:busy && exists('*timer_start')
    " CmdlineLeave precedes command execution. Let a quit replace Normal
    " with Finish without parsing command text or delaying Esc.
    call timer_start(0, {timer -> s:Dispatch()})
  else
    call s:Dispatch()
  endif
endfunction

function! s:Start() abort
  if has('nvim')
    let s:active = !empty(nvim_list_uis())
  else
    let s:active = has('gui_running') || (has('ttyin') && has('ttyout') && mode(1) !~# '^c[ev]')
  endif
  if mode() !~# '^[iR]'
    call s:Change('normal')
  endif
endfunction

function! s:Stop() abort
  if !s:active || !exists('s:job')
    return
  endif
  let s:active = 0
  if s:restore
    " A lost reply or manual switch makes the last requested mode unreliable.
    " Let the desktop check the actual layout after any in-flight job.
    let s:pending = 'finish'
    let l:budget = s:busy ? 4.5 : 2.5
    call s:Dispatch()
    let l:start = reltime()
    while s:busy && reltimefloat(reltime(l:start)) < l:budget
      sleep 5m
    endwhile
  endif
  let s:pending = ''
  if s:busy && has('nvim')
    " Vim stops jobs on exit. Neovim may otherwise wait for a stale switch.
    call jobstop(s:job)
  endif
endfunction

augroup rex_im_select
  autocmd!
  autocmd VimEnter * call <SID>Start()
  autocmd InsertEnter * call <SID>Change('insert')
  autocmd InsertLeave * call <SID>Change('normal')
  autocmd CmdlineLeave [:/?] call <SID>Change('normal', getcmdtype() ==# ':')
  autocmd VimLeavePre * call <SID>Stop()
augroup END

if v:vim_did_enter
  call s:Start()
endif
