# - $PLUCK_COMPLETION_TRIGGER   (default: '**')
# - $PLUCK_COMPLETION_OPTS      (default: empty)
# - $PLUCK_COMPLETION_PATH_OPTS (default: empty)
# - $PLUCK_COMPLETION_DIR_OPTS  (default: empty)

if [[ $- =~ i ]]; then


# To use custom commands instead of find, override _pluck_compgen_{path,dir}
#
#   _pluck_compgen_path() {
#     echo "$1"
#     command find -L "$1" \
#       -name .git -prune -o -name .hg -prune -o -name .svn -prune -o \( -type d -o -type f -o -type l \) \
#       -a -not -path "$1" -print 2> /dev/null | command sed 's@^\./@@'
#   }
#
#   _pluck_compgen_dir() {
#     command find -L "$1" \
#       -name .git -prune -o -name .hg -prune -o -name .svn -prune -o -type d \
#       -a -not -path "$1" -print 2> /dev/null | command sed 's@^\./@@'
#   }

###########################################################

#----BEGIN shfmt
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
  if [[ "$(type -t _pluck_comprun 2>&1)" == function ]]; then
    _pluck_comprun "$@"
  elif [[ -n ${TMUX_PANE-} ]] && { [[ ${PLUCK_TMUX:-0} != 0 ]] || [[ -n ${PLUCK_TMUX_OPTS-} ]]; }; then
    shift
    pluck-tmux ${PLUCK_TMUX_OPTS:--d${PLUCK_TMUX_HEIGHT:-40%}} -- "$@"
  else
    shift
    pluck "$@"
  fi
}

__pluck_orig_completion() {
  local l comp f cmd
  while read -r l; do
    if [[ $l =~ ^(.*\ -F)\ *([^ ]*).*\ ([^ ]*)$ ]]; then
      comp="${BASH_REMATCH[1]}"
      f="${BASH_REMATCH[2]}"
      cmd="${BASH_REMATCH[3]}"
      [[ $f == _pluck_* ]] && continue
      builtin printf -v "_pluck_orig_completion_${cmd//[^A-Za-z0-9_]/_}" "%s" "${comp} %s ${cmd} #${f}"
      if [[ $l == *" -o nospace "* ]] && [[ ${__pluck_nospace_commands-} != *" $cmd "* ]]; then
        __pluck_nospace_commands="${__pluck_nospace_commands-} $cmd "
      fi
    fi
  done
}

# @param $1 cmd - Command name for which the original completion is searched
# @var[out] REPLY - Original function name is returned
__pluck_orig_completion_get_orig_func() {
  local cmd orig_var orig
  cmd=$1
  orig_var="_pluck_orig_completion_${cmd//[^A-Za-z0-9_]/_}"
  orig="${!orig_var-}"
  REPLY="${orig##*#}"
  [[ $REPLY ]] && type "$REPLY" &> /dev/null
}

# @param $1 cmd - Command name for which the original completion is searched
# @param $2 func - pluck's completion function to replace the original function
# @var[out] REPLY - Completion setting is returned as a string to "eval"
__pluck_orig_completion_instantiate() {
  local cmd func orig_var orig
  cmd=$1
  func=$2
  orig_var="_pluck_orig_completion_${cmd//[^A-Za-z0-9_]/_}"
  orig="${!orig_var-}"
  orig="${orig%#*}"
  [[ $orig == *' %s '* ]] || return 1
  builtin printf -v REPLY "$orig" "$func"
}

_pluck_opts_completion() {
  local cur prev opts
  COMPREPLY=()
  cur="${COMP_WORDS[COMP_CWORD]}"
  prev="${COMP_WORDS[COMP_CWORD - 1]}"
  opts="
    +c --no-color
    +i --no-ignore-case
    +s --no-sort
    +x --no-extended
    --accept-nth
    --ansi
    --bash
    --bind
    --border
    --border-label
    --border-label-pos
    --color
    --cycle
    --disabled
    --ellipsis
    --expect
    --filepath-word
    --fish
    --footer
    --footer-border
    --footer-label
    --footer-label-pos
    --freeze-left
    --freeze-right
    --gap
    --gap-line
    --ghost
    --gutter
    --gutter-raw
    --header
    --header-border
    --header-first
    --header-label
    --header-label-pos
    --header-lines
    --header-lines-border
    --height
    --highlight-line
    --history
    --history-size
    --hscroll-off
    --id-nth
    --info
    --info-command
    --input-border
    --input-label
    --input-label-pos
    --jump-labels
    --keep-right
    --layout
    --listen
    --listen-unsafe
    --list-border
    --list-label
    --list-label-pos
    --literal
    --man
    --margin
    --marker
    --marker-multi-line
    --min-height
    --no-bold
    --no-hscroll
    --no-input
    --no-multi-line
    --no-scrollbar
    --no-separator
    --padding
    --pointer
    --preview
    --preview-border
    --preview-label
    --preview-label-pos
    --preview-window
    --print-query
    --print0
    --prompt
    --raw
    --read0
    --scheme
    --scroll-off
    --scrollbar
    --separator
    --smart-case
    --style
    --sync
    --tabstop
    --tac
    --tail
    --tiebreak
    --tmux
    --track
    --version
    --walker
    --walker-root
    --walker-skip
    --with-nth
    --with-shell
    --wrap
    --wrap-sign
    --preview-wrap-sign
    --zsh
    -0 --exit-0
    -1 --select-1
    -d --delimiter
    -e --exact
    -f --filter
    -h --help
    -i --ignore-case
    -m --multi
    -n --nth
    -q --query
    --"

  case "${prev}" in
    --scheme)
      COMPREPLY=($(compgen -W "default path history" -- "$cur"))
      return 0
      ;;
    --tiebreak)
      COMPREPLY=($(compgen -W "length chunk pathname begin end index" -- "$cur"))
      return 0
      ;;
    --color)
      COMPREPLY=($(compgen -W "dark light base16 16 bw no" -- "$cur"))
      return 0
      ;;
    --layout)
      COMPREPLY=($(compgen -W "default reverse reverse-list" -- "$cur"))
      return 0
      ;;
    --info)
      COMPREPLY=($(compgen -W "default right hidden inline inline-right" -- "$cur"))
      return 0
      ;;
    --wrap)
      COMPREPLY=($(compgen -W "char word" -- "$cur"))
      return 0
      ;;
    --style)
      COMPREPLY=($(compgen -W "default minimal full" -- "$cur"))
      return 0
      ;;
    --preview-window)
      COMPREPLY=($(compgen -W "
      default
      hidden
      nohidden
      wrap
      wrap-word
      nowrap
      cycle
      nocycle
      up top
      down bottom
      left
      right
      rounded border border-rounded
      border-line
      sharp border-sharp
      border-bold
      border-block
      border-thinblock
      border-double
      noborder border-none
      border-horizontal
      border-vertical
      border-up border-top
      border-down border-bottom
      border-left
      border-right
      follow
      nofollow
      info
      noinfo" -- "$cur"))
      return 0
      ;;
    --border | --list-border | --header-border | --header-lines-border | --footer-border | --input-border | --preview-border)
      COMPREPLY=($(compgen -W "line rounded sharp bold block thinblock double horizontal vertical top bottom left right none" -- "$cur"))
      return 0
      ;;
    --border-label-pos | --preview-label-pos | --list-label-pos | --header-label-pos | --footer-label-pos | --input-label-pos)
      COMPREPLY=($(compgen -W "center bottom top" -- "$cur"))
      return 0
      ;;
  esac

  if [[ $cur =~ ^-|\+ ]]; then
    COMPREPLY=($(compgen -W "${opts}" -- "$cur"))
    return 0
  fi

  return 0
}

_pluck_handle_dynamic_completion() {
  local cmd ret REPLY orig_cmd orig_complete
  cmd="$1"
  shift
  orig_cmd="$1"
  if __pluck_orig_completion_get_orig_func "$cmd"; then
    "$REPLY" "$@"
  elif [[ -n ${_pluck_completion_loader-} ]]; then
    orig_complete=$(complete -p "$orig_cmd" 2> /dev/null)
    $_pluck_completion_loader "$@"
    ret=$?
    # _completion_loader may not have updated completion for the command
    if [[ "$(complete -p "$orig_cmd" 2> /dev/null)" != "$orig_complete" ]]; then
      __pluck_orig_completion < <(complete -p "$orig_cmd" 2> /dev/null)
      __pluck_orig_completion_get_orig_func "$cmd" || ret=1

      # Update orig_complete by _pluck_orig_completion entry
      [[ $orig_complete =~ ' -F '(_pluck_[^ ]+)' ' ]] &&
        __pluck_orig_completion_instantiate "$cmd" "${BASH_REMATCH[1]}" &&
        orig_complete=$REPLY

      if [[ ${__pluck_nospace_commands-} == *" $orig_cmd "* ]]; then
        eval "${orig_complete/ -F / -o nospace -F }"
      else
        eval "$orig_complete"
      fi
    fi
    [[ $ret -eq 0 ]] && return 124
    return $ret
  fi
}

__pluck_generic_path_completion() {
  local cur base dir leftover matches trigger cmd
  cmd="${COMP_WORDS[0]}"
  if [[ $cmd == \\* ]]; then
    cmd="${cmd:1}"
  fi
  COMPREPLY=()
  trigger=${PLUCK_COMPLETION_TRIGGER-'**'}
  [[ $COMP_CWORD -ge 0 ]] && cur="${COMP_WORDS[COMP_CWORD]}"
  if [[ $cur == *"$trigger" ]] && [[ $cur != *'$('* ]] && [[ $cur != *':='* ]] && [[ $cur != *'`'* ]]; then
    base=${cur:0:${#cur}-${#trigger}}
    eval "base=$base" 2> /dev/null || return

    dir=
    [[ $base == *"/"* ]] && dir="$base"
    while true; do
      if [[ -z $dir ]] || [[ -d $dir ]]; then
        leftover=${base/#"$dir"/}
        leftover=${leftover/#\//}
        [[ -z $dir ]] && dir='.'
        [[ $dir != "/" ]] && dir="${dir/%\//}"
        matches=$(
          export PLUCK_DEFAULT_OPTS=$(__pluck_defaults "--reverse --scheme=path" "${PLUCK_COMPLETION_OPTS-} $2")
          unset PLUCK_DEFAULT_COMMAND PLUCK_DEFAULT_OPTS_FILE
          if [[ $1 =~ dir ]]; then
            eval "rest=(${PLUCK_COMPLETION_DIR_OPTS-})"
          else
            eval "rest=(${PLUCK_COMPLETION_PATH_OPTS-})"
          fi
          if declare -F "$1" > /dev/null; then
            eval "$1 $(builtin printf %q "$dir")" | __pluck_comprun "$4" -q "$leftover" "${rest[@]}"
          else
            if [[ $1 =~ dir ]]; then
              walker=dir,follow
            else
              walker=file,dir,follow,hidden
            fi
            __pluck_comprun "$4" -q "$leftover" --walker "$walker" --walker-root="$dir" "${rest[@]}"
          fi | while read -r item; do
            builtin printf "%q " "${item%$3}$3"
          done
        )
        matches=${matches% }
        [[ -z $3 ]] && [[ ${__pluck_nospace_commands-} == *" ${COMP_WORDS[0]} "* ]] && matches="$matches "
        if [[ -n $matches ]]; then
          COMPREPLY=("$matches")
        else
          COMPREPLY=("$cur")
        fi
        # To redraw line after pluck closes (builtin printf '\e[5n')
        bind '"\e[0n": redraw-current-line' 2> /dev/null
        builtin printf '\e[5n'
        return 0
      fi
      dir=$(command dirname "$dir")
      [[ $dir =~ /$ ]] || dir="$dir"/
    done
  else
    shift
    shift
    shift
    _pluck_handle_dynamic_completion "$cmd" "$@"
  fi
}

_pluck_complete() {
  # Split arguments around --
  local args rest str_arg i sep
  args=("$@")
  sep=
  for i in "${!args[@]}"; do
    if [[ ${args[$i]} == -- ]]; then
      sep=$i
      break
    fi
  done
  if [[ -n $sep ]]; then
    str_arg=
    rest=("${args[@]:$((sep + 1)):${#args[@]}}")
    args=("${args[@]:0:sep}")
  else
    str_arg=$1
    args=()
    shift
    rest=("$@")
  fi

  local cur selected trigger cmd post
  post="$(caller 0 | __pluck_exec_awk '{print $2}')_post"
  type -t "$post" > /dev/null 2>&1 || post='command cat'

  trigger=${PLUCK_COMPLETION_TRIGGER-'**'}
  cmd="${COMP_WORDS[0]}"
  cur="${COMP_WORDS[COMP_CWORD]}"
  if [[ $cur == *"$trigger" ]] && [[ $cur != *'$('* ]] && [[ $cur != *':='* ]] && [[ $cur != *'`'* ]]; then
    cur=${cur:0:${#cur}-${#trigger}}

    selected=$(
      PLUCK_DEFAULT_OPTS=$(__pluck_defaults "--reverse" "${PLUCK_COMPLETION_OPTS-} $str_arg") \
      PLUCK_DEFAULT_OPTS_FILE='' \
        __pluck_comprun "${rest[0]}" "${args[@]}" -q "$cur" | eval "$post" | command tr '\n' ' '
    )
    selected=${selected% } # Strip trailing space not to repeat "-o nospace"
    if [[ -n $selected ]]; then
      COMPREPLY=("$selected")
    else
      COMPREPLY=("$cur")
    fi
    bind '"\e[0n": redraw-current-line' 2> /dev/null
    builtin printf '\e[5n'
    return 0
  else
    _pluck_handle_dynamic_completion "$cmd" "${rest[@]}"
  fi
}

_pluck_path_completion() {
  __pluck_generic_path_completion _pluck_compgen_path "-m" "" "$@"
}

# Deprecated. No file only completion.
_pluck_file_completion() {
  _pluck_path_completion "$@"
}

_pluck_dir_completion() {
  __pluck_generic_path_completion _pluck_compgen_dir "" "/" "$@"
}

_pluck_complete_kill() {
  _pluck_proc_completion "$@"
}

_pluck_proc_completion() {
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
        command ps --everyone --full --windows                 # For cygwin
    )
}

_pluck_proc_completion_post() {
  __pluck_exec_awk '{print $2}'
}

# To use custom hostname lists, override __pluck_list_hosts.
# The function is expected to print hostnames, one per line as well as in the
# desired sorting and with any duplicates removed, to standard output.
#
# e.g.
#   # Use bash-completions’s _known_hosts_real() for getting the list of hosts
#   __pluck_list_hosts() {
#     # Set the local attribute for any non-local variable that is set by _known_hosts_real()
#     local COMPREPLY=()
#     _known_hosts_real ''
#     builtin printf '%s\n' "${COMPREPLY[@]}" | command sort -u --version-sort
#   }
if ! declare -F __pluck_list_hosts > /dev/null; then
  __pluck_list_hosts() {
    command sort -u \
      <(
        # Note: To make the pathname expansion of "~/.ssh/config.d/*" work
        # properly, we need to adjust the related shell options.  We need to
        # unset "set -f" and "GLOBIGNORE", which disable the pathname expansion
        # totally or partially.  We need to unset "dotglob" and "nocaseglob" to
        # avoid matching unwanted files.  We need to unset "failglob" to avoid
        # outputting the error messages to the terminal when no matching is
        # found.  We need to set "nullglob" to avoid attempting to read the
        # literal filename '~/.ssh/config.d/*' when no matching is found.
        set +f
        GLOBIGNORE=
        shopt -u dotglob nocaseglob failglob
        shopt -s nullglob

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

_pluck_host_completion() {
  _pluck_complete +m -- "$@" < <(__pluck_list_hosts)
}

# Values for $1 $2 $3 are described here
# https://www.gnu.org/software/bash/manual/html_node/Programmable-Completion.html
# > the first argument ($1) is the name of the command whose arguments are being completed,
# > the second argument ($2) is the word being completed,
# > and the third argument ($3) is the word preceding the word being completed on the current command line.
_pluck_complete_ssh() {
  case $3 in
    -i | -F | -E)
      _pluck_path_completion "$@"
      ;;
    *)
      local user=
      [[ $2 =~ '@' ]] && user="${2%%@*}@"
      _pluck_complete +m -- "$@" < <(__pluck_list_hosts | __pluck_exec_awk -v user="$user" '{print user $0}')
      ;;
  esac
}

_pluck_var_completion() {
  _pluck_complete -m -- "$@" < <(
    declare -xp | command sed -En 's|^declare [^ ]+ ([^=]+).*|\1|p'
  )
}

_pluck_alias_completion() {
  _pluck_complete -m -- "$@" < <(
    alias | command sed -En 's|^alias ([^=]+).*|\1|p'
  )
}

# pluck options
complete -o default -F _pluck_opts_completion pluck
# pluck-tmux is a thin pluck wrapper that has only a few more options than pluck
# itself. As a quick improvement we take pluck's completion. Adding the few extra
# pluck-tmux specific options (like `-w WIDTH`) are left as a future patch.
complete -o default -F _pluck_opts_completion pluck-tmux

# Default path completion
__pluck_default_completion() {
  __pluck_generic_path_completion _pluck_compgen_path "-m" "" "$@"

  # Dynamic completion loader has updated the completion for the command
  if [[ $? -eq 124 ]]; then
    # We trigger _pluck_setup_completion so that fuzzy completion for the command
    # still works. However, loader can update the completion for multiple
    # commands at once, and fuzzy completion will no longer work for those
    # other commands. e.g. pytest -> py.test, pytest-2, pytest-3, etc
    _pluck_setup_completion path "$1"
    return 124
  fi
}

# Set fuzzy path completion as the default completion for all commands.
# We can't set up default completion,
# 1. if it's already set up by another script
# 2. or if the current version of bash doesn't support -D option
complete | command grep -q __pluck_default_completion ||
  complete | command grep -- '-D$' | command grep -qv _comp_complete_load ||
  complete -D -F __pluck_default_completion -o default -o bashdefault 2> /dev/null

d_cmds="${PLUCK_COMPLETION_DIR_COMMANDS-cd pushd rmdir}"

# NOTE: $PLUCK_COMPLETION_PATH_COMMANDS and $PLUCK_COMPLETION_VAR_COMMANDS are
# undocumented and subject to change in the future.
#
# NOTE: Although we have default completion, we still need to set up completion
# for each command in case they already have completion set up by another script.
a_cmds="${PLUCK_COMPLETION_PATH_COMMANDS-"
  awk bat cat code diff diff3
  emacs emacsclient ex file ftp g++ gcc gvim head hg hx java
  javac ld less more mvim nvim patch perl python ruby
  sed sftp sort source tail tee uniq vi view vim wc xdg-open
  basename bunzip2 bzip2 chmod chown curl cp dirname du
  find git grep gunzip gzip hg jar
  ln ls mv open rm rsync scp
  svn tar unzip zip"}"
v_cmds="${PLUCK_COMPLETION_VAR_COMMANDS-export unset printenv}"

# Preserve existing completion
__pluck_orig_completion < <(complete -p $d_cmds $a_cmds $v_cmds unalias kill ssh 2> /dev/null)

if type _comp_load > /dev/null 2>&1; then
  # _comp_load was added in bash-completion 2.12 to replace _completion_loader.
  # We use it without -D option so that it does not use _comp_complete_minimal as the fallback.
  _pluck_completion_loader=_comp_load
elif type __load_completion > /dev/null 2>&1; then
  # In bash-completion 2.11, _completion_loader internally calls __load_completion
  # and if it returns a non-zero status, it sets the default 'minimal' completion.
  _pluck_completion_loader=__load_completion
elif type _completion_loader > /dev/null 2>&1; then
  _pluck_completion_loader=_completion_loader
fi

__pluck_defc() {
  local cmd func opts REPLY
  cmd="$1"
  func="$2"
  opts="$3"
  if __pluck_orig_completion_instantiate "$cmd" "$func"; then
    eval "$REPLY"
  else
    eval "complete -F \"$func\" $opts \"$cmd\""
  fi
}

# Anything
for cmd in $a_cmds; do
  __pluck_defc "$cmd" _pluck_path_completion "-o default -o bashdefault"
done

# Directory
for cmd in $d_cmds; do
  __pluck_defc "$cmd" _pluck_dir_completion "-o bashdefault -o nospace -o dirnames"
done

# Variables
for cmd in $v_cmds; do
  __pluck_defc "$cmd" _pluck_var_completion "-o default -o nospace -v"
done

# Aliases
__pluck_defc unalias _pluck_alias_completion "-a"

# Processes
__pluck_defc kill _pluck_proc_completion "-o default -o bashdefault"

# ssh
__pluck_defc ssh _pluck_complete_ssh "-o default -o bashdefault"

unset cmd d_cmds a_cmds v_cmds

_pluck_setup_completion() {
  local kind fn cmd
  kind=$1
  fn=_pluck_${1}_completion
  if [[ $# -lt 2 ]] || ! type -t "$fn" > /dev/null; then
    echo "usage: ${FUNCNAME[0]} path|dir|var|alias|host|proc COMMANDS..."
    return 1
  fi
  shift
  __pluck_orig_completion < <(complete -p "$@" 2> /dev/null)
  for cmd in "$@"; do
    case "$kind" in
      dir) __pluck_defc "$cmd" "$fn" "-o nospace -o dirnames" ;;
      var) __pluck_defc "$cmd" "$fn" "-o default -o nospace -v" ;;
      alias) __pluck_defc "$cmd" "$fn" "-a" ;;
      *) __pluck_defc "$cmd" "$fn" "-o default -o bashdefault" ;;
    esac
  done
}
#----END shfmt

fi
