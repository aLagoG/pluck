# - $PLUCK_COMPLETION_TRIGGER   (default: '**')
# - $PLUCK_COMPLETION_OPTS      (default: empty)
# - $PLUCK_COMPLETION_PATH_OPTS (default: empty)
# - $PLUCK_COMPLETION_DIR_OPTS  (default: empty)


# Both branches of the following `if` do the same thing -- define
# __pluck_completion_options such that `eval $__pluck_completion_options` sets
# all options to the same values they currently have. We'll do just that at
# the bottom of the file after changing options to what we prefer.
#
# IMPORTANT: Until we get to the `emulate` line, all words that *can* be quoted
# *must* be quoted in order to prevent alias expansion. In addition, code must
# be written in a way works with any set of zsh options. This is very tricky, so
# careful when you change it.
#
# Start by loading the builtin zsh/parameter module. It provides `options`
# associative array that stores current shell options.
if 'zmodload' 'zsh/parameter' 2>'/dev/null' && (( ${+options} )); then
  # This is the fast branch and it gets taken on virtually all Zsh installations.
  #
  # ${(kv)options[@]} expands to array of keys (option names) and values ("on"
  # or "off"). The subsequent expansion# with (j: :) flag joins all elements
  # together separated by spaces. __pluck_completion_options ends up with a value
  # like this: "options=(shwordsplit off aliases on ...)".
  __pluck_completion_options="options=(${(j: :)${(kv)options[@]}})"
else
  # This branch is much slower because it forks to get the names of all
  # zsh options. It's possible to eliminate this fork but it's not worth the
  # trouble because this branch gets taken only on very ancient or broken
  # zsh installations.
  () {
    # That `()` above defines an anonymous function. This is essentially a scope
    # for local parameters. We use it to avoid polluting global scope.
    'local' '__pluck_opt'
    __pluck_completion_options="setopt"
    # `set -o` prints one line for every zsh option. Each line contains option
    # name, some spaces, and then either "on" or "off". We just want option names.
    # Expansion with (@f) flag splits a string into lines. The outer expansion
    # removes spaces and everything that follow them on every line. __pluck_opt
    # ends up iterating over option names: shwordsplit, aliases, etc.
    for __pluck_opt in "${(@)${(@f)$(set -o)}%% *}"; do
      if [[ -o "$__pluck_opt" ]]; then
        # Option $__pluck_opt is currently on, so remember to set it back on.
        __pluck_completion_options+=" -o $__pluck_opt"
      else
        # Option $__pluck_opt is currently off, so remember to set it back off.
        __pluck_completion_options+=" +o $__pluck_opt"
      fi
    done
    # The value of __pluck_completion_options here looks like this:
    # "setopt +o shwordsplit -o aliases ..."
  }
fi

# Enable the default zsh options (those marked with <Z> in `man zshoptions`)
# but without `aliases`. Aliases in functions are expanded when functions are
# defined, so if we disable aliases here, we'll be sure to have no pesky
# aliases in any of our functions. This way we won't need prefix every
# command with `command` or to quote every word to defend against global
# aliases. Note that `aliases` is not the only option that's important to
# control. There are several others that could wreck havoc if they are set
# to values we don't expect. With the following `emulate` command we
# sidestep this issue entirely.
'builtin' 'emulate' 'zsh' && 'builtin' 'setopt' 'no_aliases'

# This brace is the start of try-always block. The `always` part is like
# `finally` in lesser languages. We use it to *always* restore user options.
{
# The 'emulate' command should not be placed inside the interactive if check;
# placing it there fails to disable alias expansion. See #3731.
if [[ -o interactive ]]; then

# To use custom commands instead of find, override _pluck_compgen_{path,dir}
#
#   _pluck_compgen_path() {
#     echo "$1"
#     command find -L "$1" \
#       -name .git -prune -o -name .hg -prune -o -name .svn -prune -o \( -type d -o -type f -o -type l \) \
#       -a -not -path "$1" -print 2> /dev/null | sed 's@^\./@@'
#   }
#
#   _pluck_compgen_dir() {
#     command find -L "$1" \
#       -name .git -prune -o -name .hg -prune -o -name .svn -prune -o -type d \
#       -a -not -path "$1" -print 2> /dev/null | sed 's@^\./@@'
#   }

###########################################################

#----BEGIN INCLUDE common.sh
# NOTE: Do not directly edit this section, which is copied from "common.sh".
# To modify it, one can edit "common.sh" and run "./update.sh" to apply
# the changes. See code comments in "common.sh" for the implementation details.

__pluck_defaults() {
  builtin printf '%s\n' "--height ${PLUCK_TMUX_HEIGHT:-40%} --min-height 20+ --bind=ctrl-z:ignore $1"
  command cat "${PLUCK_DEFAULT_OPTS_FILE-}" 2> /dev/null
  builtin printf '%s\n' "${PLUCK_DEFAULT_OPTS-} $2"
}

__pluck_exec_awk() {
  if [[ -z ${__pluck_awk-} ]]; then
    __pluck_awk=awk
    if [[ $OSTYPE == solaris* && -x /usr/xpg4/bin/awk ]]; then
      __pluck_awk=/usr/xpg4/bin/awk
    elif command -v mawk > /dev/null 2>&1; then
      local n x y z d
      IFS=' .' read -r n x y z d <<< $(command mawk -W version 2> /dev/null)
      [[ $n == mawk ]] &&
        (((x * 1000 + y) * 1000 + z >= 1003004)) 2> /dev/null &&
        ((d >= 20230302)) 2> /dev/null &&
        __pluck_awk=mawk
    fi
  fi
  LC_ALL=C exec "$__pluck_awk" "$@"
}
#----END INCLUDE

__pluck_comprun() {
  if [[ "$(type _pluck_comprun 2>&1)" =~ function ]]; then
    _pluck_comprun "$@"
  elif [ -n "${TMUX_PANE-}" ] && { [ "${PLUCK_TMUX:-0}" != 0 ] || [ -n "${PLUCK_TMUX_OPTS-}" ]; }; then
    shift
    if [ -n "${PLUCK_TMUX_OPTS-}" ]; then
      pluck-tmux ${(Q)${(Z+n+)PLUCK_TMUX_OPTS}} -- "$@"
    else
      pluck-tmux -d ${PLUCK_TMUX_HEIGHT:-40%} -- "$@"
    fi
  else
    shift
    pluck "$@"
  fi
}

# Extract the name of the command. e.g. ls; foo=1 ssh **<tab>
__pluck_extract_command() {
  # Control completion with the "compstate" parameter, insert and list nothing
  compstate[insert]=
  compstate[list]=
  cmd_word="${(Q)words[1]}"
}

__pluck_generic_path_completion() {
  local base lbuf compgen pluck_opts suffix tail dir leftover matches
  base=$1
  lbuf=$2
  compgen=$3
  pluck_opts=$4
  suffix=$5
  tail=$6

  setopt localoptions nonomatch
  if [[ $base = *'$('* ]] || [[ $base = *'<('* ]] || [[ $base = *'>('* ]] || [[ $base = *':='* ]] || [[ $base = *'`'* ]]; then
    return
  fi
  eval "base=$base" 2> /dev/null || return
  [[ $base = *"/"* ]] && dir="$base"
  while [ 1 ]; do
    if [[ -z "$dir" || -d ${dir} ]]; then
      leftover=${base/#"$dir"}
      leftover=${leftover/#\/}
      [ -z "$dir" ] && dir='.'
      [ "$dir" != "/" ] && dir="${dir/%\//}"
      matches=$(
        export PLUCK_DEFAULT_OPTS
        PLUCK_DEFAULT_OPTS=$(__pluck_defaults "--reverse --scheme=path" "${PLUCK_COMPLETION_OPTS-}")
        unset PLUCK_DEFAULT_COMMAND PLUCK_DEFAULT_OPTS_FILE
        if [[ $compgen =~ dir ]]; then
          rest=${PLUCK_COMPLETION_DIR_OPTS-}
        else
          rest=${PLUCK_COMPLETION_PATH_OPTS-}
        fi
        if declare -f "$compgen" > /dev/null; then
          eval "$compgen $(printf %q "$dir")" | __pluck_comprun "$cmd_word" ${(Q)${(Z+n+)pluck_opts}} -q "$leftover" ${(Q)${(Z+n+)rest}}
        else
          if [[ $compgen =~ dir ]]; then
            walker=dir,follow
          else
            walker=file,dir,follow,hidden
          fi
          __pluck_comprun "$cmd_word" ${(Q)${(Z+n+)pluck_opts}} -q "$leftover" --walker "$walker" --walker-root="$dir" ${(Q)${(Z+n+)rest}} < /dev/tty
        fi | while read -r item; do
          item="${item%$suffix}$suffix"
          echo -n -E "${(q)item} "
        done
      )
      matches=${matches% }
      if [ -n "$matches" ]; then
        LBUFFER="$lbuf$matches$tail"
      fi
      zle reset-prompt
      break
    fi
    dir=$(dirname "$dir")
    dir=${dir%/}/
  done
}

_pluck_path_completion() {
  __pluck_generic_path_completion "$1" "$2" _pluck_compgen_path \
    "-m" "" " "
}

_pluck_dir_completion() {
  __pluck_generic_path_completion "$1" "$2" _pluck_compgen_dir \
    "" "/" ""
}

_pluck_feed_fifo() {
  command rm -f "$1"
  mkfifo "$1"
  cat <&0 > "$1" &|
}

_pluck_complete() {
  setopt localoptions ksh_arrays
  # Split arguments around --
  local args rest str_arg i sep
  args=("$@")
  sep=
  for i in {0..${#args[@]}}; do
    if [[ "${args[$i]-}" = -- ]]; then
      sep=$i
      break
    fi
  done
  if [[ -n "$sep" ]]; then
    str_arg=
    rest=("${args[@]:$((sep + 1)):${#args[@]}}")
    args=("${args[@]:0:$sep}")
  else
    str_arg=$1
    args=()
    shift
    rest=("$@")
  fi

  local fifo lbuf matches post
  fifo="${TMPDIR:-/tmp}/pluck-complete-fifo-$$"
  lbuf=${rest[0]}
  post="${funcstack[1]}_post"
  type $post > /dev/null 2>&1 || post=cat

  _pluck_feed_fifo "$fifo"
  matches=$(
    PLUCK_DEFAULT_OPTS=$(__pluck_defaults "--reverse" "${PLUCK_COMPLETION_OPTS-} $str_arg") \
    PLUCK_DEFAULT_OPTS_FILE='' \
      __pluck_comprun "$cmd_word" "${args[@]}" -q "${(Q)prefix}" < "$fifo" | $post | tr '\n' ' ')
  if [ -n "$matches" ]; then
    LBUFFER="$lbuf$matches"
  fi
  command rm -f "$fifo"
}

# To use custom hostname lists, override __pluck_list_hosts.
# The function is expected to print hostnames, one per line as well as in the
# desired sorting and with any duplicates removed, to standard output.
if ! declare -f __pluck_list_hosts > /dev/null; then
  __pluck_list_hosts() {
    command sort -u \
      <(
        # Note: To make the pathname expansion of "~/.ssh/config.d/*" work
        # properly, we need to adjust the related shell options.  We need to
        # unset "NO_GLOB" (or reset "GLOB"), which disable the pathname
        # expansion totally.  We need to unset "DOT_GLOB" and set "CASE_GLOB"
        # to avoid matching unwanted files.  We need to set "NULL_GLOB" to
        # avoid attempting to read the literal filename '~/.ssh/config.d/*'
        # when no matching is found.
        setopt GLOB NO_DOT_GLOB CASE_GLOB NO_NOMATCH NULL_GLOB

        __pluck_exec_awk '
          # Note: mawk <= 1.3.3-20090705 does not support the POSIX brackets of
          # the form [[:blank:]], and Ubuntu 18.04 LTS still uses this
          # 16-year-old mawk unfortunately.  We need to use [ \t] instead.
          match(tolower($0), /^[ \t]*host(name)?[ \t]*[ \t=]/) {
            $0 = substr($0, RLENGTH + 1) # Remove "Host(name)?=?"
            sub(/#.*/, "")
            for (i = 1; i <= NF; i++)
              if ($i !~ /[*?%]/)
                print $i
          }
        ' ~/.ssh/config ~/.ssh/config.d/* /etc/ssh/ssh_config 2> /dev/null
      ) \
      <(
        __pluck_exec_awk -F ',' '
          match($0, /^[][a-zA-Z0-9.,:-]+/) {
            $0 = substr($0, 1, RLENGTH)
            gsub(/[][]|:[^,]*/, "")
            for (i = 1; i <= NF; i++)
              print $i
          }
        ' ~/.ssh/known_hosts 2> /dev/null
      ) \
      <(
        __pluck_exec_awk '
          {
            sub(/#.*/, "")
            for (i = 2; i <= NF; i++)
              if ($i != "0.0.0.0")
                print $i
          }
        ' /etc/hosts 2> /dev/null
      )
  }
fi

_pluck_complete_telnet() {
  _pluck_complete +m -- "$@" < <(__pluck_list_hosts)
}

# The first and the only argument is the LBUFFER without the current word that contains the trigger.
# The current word without the trigger is in the $prefix variable passed from the caller.
_pluck_complete_ssh() {
  local -a tokens
  tokens=(${(z)1})
  case ${tokens[-1]} in
    -i|-F|-E)
      _pluck_path_completion "$prefix" "$1"
      ;;
    *)
      local user
      [[ $prefix =~ @ ]] && user="${prefix%%@*}@"
      _pluck_complete +m -- "$@" < <(__pluck_list_hosts | __pluck_exec_awk -v user="$user" '{print user $0}')
      ;;
  esac
}

_pluck_complete_export() {
  _pluck_complete -m -- "$@" < <(
    declare -xp | sed 's/=.*//' | sed 's/.* //'
  )
}

_pluck_complete_unset() {
  _pluck_complete -m -- "$@" < <(
    declare -xp | sed 's/=.*//' | sed 's/.* //'
  )
}

_pluck_complete_unalias() {
  _pluck_complete +m -- "$@" < <(
    alias | sed 's/=.*//'
  )
}

_pluck_complete_kill() {
  local transformer
  transformer='
    if [[ $PLUCK_KEY =~ ctrl|alt|shift ]] && [[ -n $PLUCK_NTH ]]; then
      nths=( ${PLUCK_NTH//,/ } )
      new_nths=()
      found=0
      for nth in ${nths[@]}; do
        if [[ $nth = $PLUCK_CLICK_HEADER_NTH ]]; then
          found=1
        else
          new_nths+=($nth)
        fi
      done
      [[ $found = 0 ]] && new_nths+=($PLUCK_CLICK_HEADER_NTH)
      new_nths=${new_nths[*]}
      new_nths=${new_nths// /,}
      echo "change-nth($new_nths)+change-prompt($new_nths> )"
    else
      if [[ $PLUCK_NTH = $PLUCK_CLICK_HEADER_NTH ]]; then
        echo "change-nth()+change-prompt(> )"
      else
        echo "change-nth($PLUCK_CLICK_HEADER_NTH)+change-prompt($PLUCK_CLICK_HEADER_WORD> )"
      fi
    fi
  '
  _pluck_complete -m --header-lines=1 --no-preview --wrap --color fg:dim,nth:regular \
    --bind "click-header:transform:$transformer" -- "$@" < <(
    command ps -eo user,pid,ppid,start,time,command 2> /dev/null ||
      command ps -eo user,pid,ppid,time,args 2> /dev/null || # For BusyBox
      command ps --everyone --full --windows # For cygwin
  )
}

_pluck_complete_kill_post() {
  __pluck_exec_awk '{print $2}'
}

pluck-completion() {
  local tokens prefix trigger tail matches lbuf d_cmds cursor_pos cmd_word
  setopt localoptions noshwordsplit noksh_arrays noposixbuiltins

  # http://zsh.sourceforge.net/FAQ/zshfaq03.html
  # http://zsh.sourceforge.net/Doc/Release/Expansion.html#Parameter-Expansion-Flags
  tokens=(${(z)LBUFFER})
  if [ ${#tokens} -lt 1 ]; then
    zle ${pluck_default_completion:-expand-or-complete}
    return
  fi

  # Explicitly allow for empty trigger.
  trigger=${PLUCK_COMPLETION_TRIGGER-'**'}
  [[ -z $trigger && ${LBUFFER[-1]} == ' ' ]] && tokens+=("")

  # When the trigger starts with ';', it becomes a separate token
  if [[ ${LBUFFER} = *"${tokens[-2]-}${tokens[-1]}" ]]; then
    tokens[-2]="${tokens[-2]-}${tokens[-1]}"
    tokens=(${tokens[0,-2]})
  fi

  lbuf=$LBUFFER
  tail=${LBUFFER:$(( ${#LBUFFER} - ${#trigger} ))}

  # Trigger sequence given
  if [ ${#tokens} -gt 1 -a "$tail" = "$trigger" ]; then
    d_cmds=(${=PLUCK_COMPLETION_DIR_COMMANDS-cd pushd rmdir})

    {
      cursor_pos=$CURSOR
      # Move the cursor before the trigger to preserve word array elements when
      # trigger chars like ';' or '`' would otherwise reset the 'words' array.
      CURSOR=$((cursor_pos - ${#trigger} - 1))
      # Check if at least one completion system (old or new) is active.
      # If at least one user-defined completion widget is detected, nothing will
      # be completed if neither the old nor the new completion system is enabled.
      # In such cases, the 'zsh/compctl' module is loaded as a fallback.
      if ! zmodload -F zsh/parameter p:functions 2>/dev/null || ! (( ${+functions[compdef]} )); then
        zmodload -F zsh/compctl 2>/dev/null
      fi
      # Create a completion widget to access the 'words' array (man zshcompwid)
      zle -C __pluck_extract_command .complete-word __pluck_extract_command
      zle __pluck_extract_command
    } always {
      CURSOR=$cursor_pos
      # Delete the completion widget
      zle -D __pluck_extract_command  2>/dev/null
    }

    [ -z "$trigger"      ] && prefix=${tokens[-1]} || prefix=${tokens[-1]:0:-${#trigger}}
    if [[ $prefix = *'$('* ]] || [[ $prefix = *'<('* ]] || [[ $prefix = *'>('* ]] || [[ $prefix = *':='* ]] || [[ $prefix = *'`'* ]]; then
      return
    fi
    [ -n "${tokens[-1]}" ] && lbuf=${lbuf:0:-${#tokens[-1]}}

    if eval "noglob type _pluck_complete_${cmd_word} >/dev/null"; then
      prefix="$prefix" eval _pluck_complete_${cmd_word} ${(q)lbuf}
      zle reset-prompt
    elif [ ${d_cmds[(i)$cmd_word]} -le ${#d_cmds} ]; then
      _pluck_dir_completion "$prefix" "$lbuf"
    else
      _pluck_path_completion "$prefix" "$lbuf"
    fi
  # Fall back to default completion
  else
    zle ${pluck_default_completion:-expand-or-complete}
  fi
}

[ -z "$pluck_default_completion" ] && {
  binding=$(bindkey '^I')
  [[ $binding =~ 'undefined-key' ]] || pluck_default_completion=$binding[(s: :w)2]
  unset binding
}

# Normal widget
zle     -N   pluck-completion
bindkey '^I' pluck-completion
fi

} always {
  # Restore the original options.
  eval $__pluck_completion_options
  'unset' '__pluck_completion_options'
}
