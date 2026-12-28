# AgentMind starts bash with this in place of your .bashrc, to hear where a command begins and ends. Your own files come first.
__agentmind_mark=$AGENTMIND_MARK __agentmind_login=$AGENTMIND_LOGIN
unset AGENTMIND_MARK AGENTMIND_LOGIN
if [ -n "$__agentmind_login" ]; then
  # What a login shell reads. bash takes no other file for one.
  [ -r /etc/profile ] && . /etc/profile
  for __agentmind_file in ~/.bash_profile ~/.bash_login ~/.profile; do
    [ -r "$__agentmind_file" ] && { . "$__agentmind_file"; break; }
  done
elif [ -r ~/.bashrc ]; then
  . ~/.bashrc
fi
unset __agentmind_login __agentmind_file
__agentmind_ended() {
  local code=$?
  __agentmind_ready=
  printf '\e]7717;%s;%s\a' "$__agentmind_mark" "$code" >/dev/tty
  return $code
}
PROMPT_COMMAND="__agentmind_ended${PROMPT_COMMAND:+$'\n'$PROMPT_COMMAND}"
if ((BASH_VERSINFO[0] * 100 + BASH_VERSINFO[1] >= 404)); then
  PS0="${PS0-}"'\e]7717;'"$__agentmind_mark"';C\a'
elif [ -z "$(trap -p DEBUG)" ]; then
  # The bash of a Mac has no PS0. This runs before each command, also before those of the prompt.
  __agentmind_begins() {
    [ -n "$__agentmind_ready" ] && [ -z "$COMP_LINE" ] && [ "$BASH_COMMAND" != __agentmind_ended ] || return 0
    __agentmind_ready=
    printf '\e]7717;%s;C\a' "$__agentmind_mark" >/dev/tty
  }
  PROMPT_COMMAND="$PROMPT_COMMAND"$'\n__agentmind_ready=1'
  trap __agentmind_begins DEBUG
fi
