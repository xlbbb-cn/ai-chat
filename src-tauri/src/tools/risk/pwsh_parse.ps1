param([string]$InPath = '')
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$b64 = [Console]::In.ReadToEnd().Trim()
$bytes = [Convert]::FromBase64String($b64)
$src = [System.Text.Encoding]::UTF8.GetString($bytes)
$tokens = $null
$errs = $null
$ast = [System.Management.Automation.Language.Parser]::ParseInput($src, [ref]$tokens, [ref]$errs)

function Get-ArgKind($a) {
  if ($a -is [System.Management.Automation.Language.StringConstantExpressionAst]) { return 'String' }
  if ($a -is [System.Management.Automation.Language.VariableExpressionAst] -or
      $a -is [System.Management.Automation.Language.ExpandableStringExpressionAst] -or
      $a -is [System.Management.Automation.Language.IndexExpressionAst] -or
      $a -is [System.Management.Automation.Language.MemberExpressionAst]) { return 'Var' }
  if ($a -is [System.Management.Automation.Language.SubExpressionAst]) { return 'Subst' }
  return 'Literal'
}

function Convert-Node($n) {
  $kind = 'Compound'
  $name = ''
  $args = @()
  $children = @()
  if ($n -is [System.Management.Automation.Language.CommandAst]) {
    $kind = 'Command'
    $name = $n.GetCommandName()
    $cne = $null
    $elements = $n.CommandElements
    for ($i = 0; $i -lt $elements.Count; $i++) {
      $e = $elements[$i]
      if ($i -eq 0 -and $e -is [System.Management.Automation.Language.StringConstantExpressionAst] -and $null -eq $cne) { $cne = $e; continue }
      if ($i -eq 0) { $cne = $e; continue }
      $ak = 'Literal'
      if ($e -is [System.Management.Automation.Language.StringConstantExpressionAst]) { $ak = 'String' }
      elseif ($e -is [System.Management.Automation.Language.VariableExpressionAst] -or $e -is [System.Management.Automation.Language.ExpandableStringExpressionAst]) { $ak = 'Var' }
      elseif ($e -is [System.Management.Automation.Language.CommandExpressionAst] -and $e.Expression -is [System.Management.Automation.Language.SubExpressionAst]) { $ak = 'Subst' }
      $args += [ordered]@{ kind = $ak; text = $e.Extent.Text; start = $e.Extent.StartOffset; end = $e.Extent.EndOffset }
    }
    $arguments = @()
    foreach ($a in $n.CommandElements) { if ($a -is [System.Management.Automation.Language.CommandParameterAst]) { } }
  }
  elseif ($n -is [System.Management.Automation.Language.PipelineAst]) {
    $kind = 'Pipeline'
    $name = 'pipeline'
    foreach ($p in $n.PipelineElements) { $children += Convert-Node $p }
  }
  elseif ($n -is [System.Management.Automation.Language.CommandExpressionAst]) {
    $children += Convert-Node $n.Expression
  }
  elseif ($n -is [System.Management.Automation.Language.IfStatementAst]) {
    $name = 'if'
    foreach ($c in $n.Clauses) { $children += Convert-Node $c.Item1; $children += Convert-Node $c.Item2 }
    if ($n.ElseClause) { $children += Convert-Node $n.ElseClause }
  }
  elseif ($n -is [System.Management.Automation.Language.LoopStatementAst]) {
    $name = $n.GetType().Name -replace 'StatementAst', ''
    if ($n.Condition) { $children += Convert-Node $n.Condition }
    $children += Convert-Node $n.Body
  }
  elseif ($n -is [System.Management.Automation.Language.SwitchStatementAst]) {
    $name = 'switch'
    $children += Convert-Node $n.Condition
    foreach ($c in $n.Clauses) { $children += Convert-Node $c.Item2 }
  }
  elseif ($n -is [System.Management.Automation.Language.FunctionDefinitionAst]) {
    $name = 'function'
    $children += Convert-Node $n.Body
  }
  elseif ($n -is [System.Management.Automation.Language.ScriptBlockExpressionAst] -or $n -is [System.Management.Automation.Language.ParamBlockAst]) {
    $name = 'scriptblock'
    foreach ($s in $n.Statements) { $children += Convert-Node $s }
  }
  elseif ($n -is [System.Management.Automation.Language.AssignmentStatementAst]) {
    $kind = 'Assign'
    $name = 'assign'
    $children += Convert-Node $n.Right
  }
  elseif ($n -is [System.Management.Automation.Language.CommandExpressionAst]) {
    $kind = 'Command'
  }
  $o = [ordered]@{ kind = $kind; name = $name.ToLower(); text = $n.Extent.Text; start = $n.Extent.StartOffset; end = $n.Extent.EndOffset; args = $args; children = $children }
  return $o
}

$nodes = @()
foreach ($s in $ast.EndBlock.Statements) { $nodes += Convert-Node $s }

$errList = @()
foreach ($e in $errs) {
  $type = 'unexpected_token'
  $expected = 'a valid statement'
  $m = $e.Message
  if ($m -match 'MissingEndCurlyBrace|缺少右大括号') { $type = 'unexpected_eof'; $expected = '}' }
  elseif ($m -match 'MissingEndParenthesis|缺少右括号') { $type = 'unexpected_eof'; $expected = ')' }
  elseif ($m -match 'MissingEndSquareBracket|缺少右方括号') { $type = 'unexpected_eof'; $expected = ']' }
  elseif ($m -match 'StringTerminator|未终止|缺少终止') { $type = 'unclosed_quote'; $expected = 'the closing quote' }
  elseif ($m -match 'Unexpected token|意外|无法识别') { $type = 'unexpected_token' }
  $errList += [ordered]@{ line = $e.Extent.StartLineNumber; col = $e.Extent.StartColumnNumber; type = $type; message = $m; expected = $expected }
}
$out = [ordered]@{ errors = $errList; nodes = $nodes }
$out | ConvertTo-Json -Depth 12 -Compress
