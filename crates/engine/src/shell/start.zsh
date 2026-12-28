# AgentMind starts zsh with this in place of your .zshenv, to hear where a command begins and ends. Your own files follow.
if [[ -n ${AGENTMIND_ZDOTDIR+set} ]]; then
  export ZDOTDIR=$AGENTMIND_ZDOTDIR
  unset AGENTMIND_ZDOTDIR
else
  unset ZDOTDIR
fi
typeset -g __agentmind_mark=$AGENTMIND_MARK
unset AGENTMIND_MARK
if [[ -o interactive ]]; then
  __agentmind_ended() { builtin print -rn -- $'\e]7717;'"$__agentmind_mark;$?"$'\a' >$TTY }
  __agentmind_begins() { builtin print -rn -- $'\e]7717;'"$__agentmind_mark;C"$'\a' >$TTY }
  precmd_functions=(__agentmind_ended $precmd_functions)
  preexec_functions+=(__agentmind_begins)
fi
[[ -r ${ZDOTDIR:-$HOME}/.zshenv ]] && builtin source ${ZDOTDIR:-$HOME}/.zshenv
