# GLOOM setup, same as scripts/install.ps1.
#   irm https://raw.githubusercontent.com/NandiVardhan2007/GLOOM/main/install.ps1 | iex
$local = if ($PSScriptRoot) { Join-Path $PSScriptRoot "scripts/install.ps1" }
if ($local -and (Test-Path -LiteralPath $local)) {
    & $local @args
} else {
    Invoke-RestMethod "https://raw.githubusercontent.com/NandiVardhan2007/GLOOM/main/scripts/install.ps1" | Invoke-Expression
}
