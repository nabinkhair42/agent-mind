set -g __agentmind_mark $AGENTMIND_MARK
set -e AGENTMIND_MARK
set -g __agentmind_code 0
function __agentmind_begins --on-event fish_preexec
    printf '\e]7717;%s;C\a' $__agentmind_mark
end
function __agentmind_ended --on-event fish_postexec
    set -g __agentmind_code $status
end
function __agentmind_prompt --on-event fish_prompt
    printf '\e]7717;%s;%s\a' $__agentmind_mark $__agentmind_code
end
