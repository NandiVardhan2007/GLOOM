# GLOOM setup, kept at this address for existing links. The installer itself is scripts/install.ps1.
#   irm https://raw.githubusercontent.com/NandiVardhan2007/GLOOM/main/install-desktop.ps1 | iex
$local = if ($PSScriptRoot) { Join-Path $PSScriptRoot "scripts/install.ps1" }
if ($local -and (Test-Path -LiteralPath $local)) {
    & $local @args
} else {
    Invoke-RestMethod "https://raw.githubusercontent.com/NandiVardhan2007/GLOOM/main/scripts/install.ps1" | Invoke-Expression
}
