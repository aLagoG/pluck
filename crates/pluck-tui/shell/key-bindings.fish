# - $PLUCK_CTRL_T_COMMAND
# - $PLUCK_CTRL_T_OPTS
# - $PLUCK_CTRL_R_COMMAND
# - $PLUCK_CTRL_R_OPTS
# - $PLUCK_ALT_C_COMMAND
# - $PLUCK_ALT_C_OPTS

# Key bindings
# ------------
function pluck_key_bindings

  # The oldest supported fish version is 3.4.0. For this message being able to be
  # displayed on older versions, the command substitution syntax $() should not
  # be used anywhere in the script, otherwise the source command will fail.
  if string match -qr -- '^[12]\\.|^3\\.[0-3]' $version
    echo "pluck key bindings script requires fish version 3.4.0 or newer." >&2
    return 1
  else if not command -q pluck
    echo "pluck was not found in path." >&2
    return 1
  end

  function __pluck_defaults
    # $argv[1]: Prepend to PLUCK_DEFAULT_OPTS_FILE and PLUCK_DEFAULT_OPTS
    # $argv[2..]: Append to PLUCK_DEFAULT_OPTS_FILE and PLUCK_DEFAULT_OPTS
    test -n "$PLUCK_TMUX_HEIGHT"; or set -l PLUCK_TMUX_HEIGHT 40%
    string join ' ' -- \
      "--height $PLUCK_TMUX_HEIGHT --min-height=20+ --bind=ctrl-z:ignore" $argv[1] \
      (test -r "$PLUCK_DEFAULT_OPTS_FILE"; and string join -- ' ' <$PLUCK_DEFAULT_OPTS_FILE) \
      $PLUCK_DEFAULT_OPTS $argv[2..]
  end

  function __pluckcmd
    test -n "$PLUCK_TMUX_HEIGHT"; or set -l PLUCK_TMUX_HEIGHT 40%
    if test -n "$PLUCK_TMUX_OPTS"
      echo "pluck-tmux $PLUCK_TMUX_OPTS -- "
    else if test "$PLUCK_TMUX" = "1"
      echo "pluck-tmux -d$PLUCK_TMUX_HEIGHT -- "
    else
      echo "pluck"
    end
  end

  function __pluck_parse_commandline -d 'Parse the current command line token and return split of existing filepath, pluck query, and optional -option= prefix'
    set -l pluck_query ''
    set -l prefix ''
    set -l dir '.'

    set -l -- match_regex '(?<pluck_query>[\\s\\S]*?(?=\\n?$)$)'
    set -l -- prefix_regex '^-[^\\s=]+=|^-(?!-)\\S'

    # Don't use option prefix if " -- " is preceded.
    string match -qv -- '* -- *' (string sub -l (commandline -Cp) -- (commandline -p))
    and set -- match_regex "(?<prefix>$prefix_regex)?$match_regex"

    # Set $prefix and expanded $pluck_query with preserved trailing newlines.
    if string match -qr -- '^\\d\\d+|^[4-9]' $version
      # fish v4.0.0 and newer
      string match -q -r -- $match_regex (commandline --current-token --tokens-expanded | string collect -N)
    else
      string match -q -r -- $match_regex (commandline --current-token --tokenize | string collect -N)
      eval set -- pluck_query (string escape -n -- $pluck_query | string replace -r -a '^\\\\(?=~)|\\\\(?=\\$\\w)' '')
    end

    if test -n "$pluck_query"
      # Normalize path in $pluck_query, set $dir to the longest existing directory.
      if string match -qr -- '^\\d\\d+|^4|^3\\.[5-9]' $version
        # fish v3.5.0 and newer
        set -- pluck_query (path normalize -- $pluck_query)
        set -- dir $pluck_query
        while not path is -d $dir
          set -- dir (path dirname $dir)
        end
      else
        string match -q -r -- '(?<pluck_query>^[\\s\\S]*?(?=\\n?$)$)' \
          (string replace -r -a -- '(?<=/)/|(?<!^)/+(?!\\n)$' '' $pluck_query | string collect -N)
        set -- dir $pluck_query
        while not test -d "$dir"
          set -- dir (dirname -z -- "$dir" | string split0)
        end
      end

      if not string match -q -- '.' $dir; or string match -qr -- '^\\.(/|$)' $pluck_query
        # Strip $dir from $pluck_query - preserve trailing newlines.
        if string match -qr -- '^\\d\\d+|^[4-9]' $version
          # fish v4.0.0 and newer
          string match -q -r -- '^'(string escape --style=regex -- $dir)'/?(?<pluck_query>[\\s\\S]*)' $pluck_query
        else
          string match -q -r -- '^/?(?<pluck_query>[\\s\\S]*?(?=\\n?$)$)' \
            (string replace -- "$dir" '' $pluck_query | string collect -N)
        end
      end
    end

    string escape -n -- "$dir" "$pluck_query" "$prefix"
  end

  # Store current token in $dir as root for the 'find' command
  function pluck-file-widget -d "List files and folders"
    set -l commandline (__pluck_parse_commandline)
    set -lx dir $commandline[1]
    set -l pluck_query $commandline[2]
    set -l prefix $commandline[3]

    set -lx PLUCK_DEFAULT_OPTS (__pluck_defaults \
      "--reverse --walker=file,dir,follow,hidden --scheme=path" \
      "--multi $PLUCK_CTRL_T_OPTS --print0")

    set -lx PLUCK_DEFAULT_COMMAND "$PLUCK_CTRL_T_COMMAND"
    set -lx PLUCK_DEFAULT_OPTS_FILE

    set -l result (eval (__pluckcmd) --walker-root=$dir --query=$pluck_query | string split0)
    and commandline -rt -- (string join -- ' ' $prefix(string escape -n -- $result))' '

    commandline -f repaint
  end

  function pluck-history-widget -d "Show command history"
    set -l -- command_line (commandline)
    set -l -- current_line (commandline -L)
    set -l -- total_lines (count $command_line)
    set -l -- pluck_query (string escape -- $command_line[$current_line])

    set -lx -- PLUCK_DEFAULT_OPTS (__pluck_defaults '' \
      '--with-nth=2.. --nth=2..,.. --scheme=history --multi --no-multi-line' \
      '--no-wrap --wrap-sign="\t\t\t↳ " --preview-wrap-sign="↳ " --freeze-left=1' \
      '--bind="alt-enter:become(set -g pluck_temp {+sf3..}; string join0 -- (string split0 -- <$pluck_temp | fish_indent -i); unlink $pluck_temp &>/dev/null)"' \
      '--bind="alt-t:change-with-nth(1,3..|3..|2..)"' \
      '--bind="shift-delete:execute-silent(eval builtin history delete -Ce -- (string escape -n -- (string split0 -- <{+sf3..})))+reload(eval $PLUCK_DEFAULT_COMMAND)"' \
      "--bind=ctrl-r:toggle-sort,alt-r:toggle-raw --highlight-line $PLUCK_CTRL_R_OPTS" \
      '--accept-nth=3.. --delimiter="\t" --tabstop=4 --read0 --print0 --with-shell='(status fish-path)\\ -c)

    # Add dynamic preview options if preview command isn't already set by user
    if string match -qvr -- '--preview[= ]' "$PLUCK_DEFAULT_OPTS"
      # Prepend the options to allow user overrides
      set -p -- PLUCK_DEFAULT_OPTS \
        '--bind="focus,multi,resize:bg-transform:if test \\"$PLUCK_COLUMNS\\" -gt 100 -a \\\\( \\"$PLUCK_SELECT_COUNT\\" -gt 0 -o \\\\( -z \\"$PLUCK_WRAP\\" -a (string join0 -- <{f3..} | string length) -gt (math $PLUCK_COLUMNS - (switch $PLUCK_WITH_NTH; case 2..; echo 13; case 1,3..; echo 25; case 3..; echo 1; end)) \\\\) -o (string split0 -- <{sf3..} | fish_indent | count) -gt 1 \\\\); echo show-preview; else; echo hide-preview; end"' \
        '--preview="test \\"$PLUCK_SELECT_COUNT\\" -gt 0; and string split0 -- <{+sf3..} | fish_indent (string match -q -- 3.\\\\* $version; or echo -- --only-indent) --ansi; and echo -n \\\\n; string collect -- \\\\#\\\\ {1} (string split0 -- <{sf3..}) | fish_indent --ansi"' \
        '--preview-window="right,50%,wrap-word,follow,info,hidden"'
    end

    set -lx PLUCK_DEFAULT_OPTS_FILE

    set -lx -- PLUCK_DEFAULT_COMMAND 'builtin history -z'

    # Enable syntax highlighting colors on fish v4.3.3 and newer
    if string match -qr -- '^\\d\\d+|^4\\.[4-9]|^4\\.3\\.[3-9]' $version
      set -a -- PLUCK_DEFAULT_OPTS '--ansi'
      set -a -- PLUCK_DEFAULT_COMMAND '--color=always --show-time=(set_color $fish_color_comment)"%F %a %T%t%s%t"(set_color $fish_color_normal)'
    else
      set -a -- PLUCK_DEFAULT_COMMAND '--show-time="%F %a %T%t%s%t"'
    end

    # Merge history from other sessions before searching
    test -z "$fish_private_mode"; and builtin history merge

    if set -l result (eval $PLUCK_DEFAULT_COMMAND \| (__pluckcmd) --query=$pluck_query | string split0)
      if test "$total_lines" -eq 1
        commandline -- $result
      else
        set -l a (math $current_line - 1)
        set -l b (math $current_line + 1)
        commandline -- $command_line[1..$a] $result
        commandline -a -- '' $command_line[$b..-1]
      end
    end

    commandline -f repaint
  end

  function pluck-cd-widget -d "Change directory"
    set -l commandline (__pluck_parse_commandline)
    set -lx dir $commandline[1]
    set -l pluck_query $commandline[2]
    set -l prefix $commandline[3]

    set -lx PLUCK_DEFAULT_OPTS (__pluck_defaults \
      "--reverse --walker=dir,follow,hidden --scheme=path" \
      "$PLUCK_ALT_C_OPTS --no-multi --print0")

    set -lx PLUCK_DEFAULT_OPTS_FILE
    set -lx PLUCK_DEFAULT_COMMAND "$PLUCK_ALT_C_COMMAND"

    if set -l result (eval (__pluckcmd) --query=$pluck_query --walker-root=$dir | string split0)
      cd -- $result
      commandline -rt -- $prefix
    end

    commandline -f repaint
  end

  if not set -q PLUCK_CTRL_R_COMMAND; or test -n "$PLUCK_CTRL_R_COMMAND"
    if test -n "$PLUCK_CTRL_R_COMMAND"
      echo "warning: PLUCK_CTRL_R_COMMAND is set to a custom command, but custom commands are not yet supported for CTRL-R" >&2
    end
    bind \cr pluck-history-widget
    bind -M insert \cr pluck-history-widget
  end

  if not set -q PLUCK_CTRL_T_COMMAND; or test -n "$PLUCK_CTRL_T_COMMAND"
    bind \ct pluck-file-widget
    bind -M insert \ct pluck-file-widget
  end

  if not set -q PLUCK_ALT_C_COMMAND; or test -n "$PLUCK_ALT_C_COMMAND"
    bind \ec pluck-cd-widget
    bind -M insert \ec pluck-cd-widget
  end

end

# Run setup
pluck_key_bindings
