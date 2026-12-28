$global:__agentmindMark = [char]27 + ']7717;' + $env:AGENTMIND_MARK + ';'
Remove-Item Env:AGENTMIND_MARK
$global:__agentmindPrompt = $function:prompt
$global:__agentmindRead = $function:PSConsoleHostReadLine
function global:prompt {
  $code = if ($global:?) { 0 } elseif ($global:LASTEXITCODE) { $global:LASTEXITCODE } else { 1 }
  [Console]::Write($global:__agentmindMark + $code + [char]7)
  & $global:__agentmindPrompt
}
if ($global:__agentmindRead) {
  function global:PSConsoleHostReadLine {
    $line = & $global:__agentmindRead
    if ($line) { [Console]::Write($global:__agentmindMark + 'C' + [char]7) }
    $line
  }
}
