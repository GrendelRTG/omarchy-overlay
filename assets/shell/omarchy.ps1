# Omarchy Overlay: Omarchy's bash setup, for PowerShell 7. Starship draws the prompt,
# zoxide remembers folders for cd, eza lists files and fzf finds them.
# Omarchy Overlay writes this file, so edits here are overwritten: put your own aliases
# in your PowerShell profile instead. Appearance > PowerShell setup > Remove takes it out.

$env:STARSHIP_CONFIG = Join-Path $PSScriptRoot 'starship.toml'
if (Get-Command starship -ErrorAction Ignore) {
    Invoke-Expression (& starship init powershell)
}

# File system
if (Get-Command eza -ErrorAction Ignore) {
    Remove-Item Alias:ls -Force -ErrorAction Ignore
    function ls { eza -lh --group-directories-first --icons=auto @args }
    function lsa { ls -a @args }
    function lt { eza --tree --level=2 --long --icons --git @args }
    function lta { lt -a @args }
}
if (Get-Command fzf -ErrorAction Ignore) {
    function ff { fzf --preview 'bat --style=numbers --color=always {}' @args }
}
function open { Invoke-Item @args }

# Directories
function .. { Set-Location .. }
function ... { Set-Location ../.. }
function .... { Set-Location ../../.. }

# Git. Omarchy's gcm is left out: in PowerShell it already means Get-Command.
if (Get-Command git -ErrorAction Ignore) {
    function g { git @args }
    function gcam { git commit -a -m @args }
    function gcad { git commit -a --amend @args }
}

# zoxide hooks the prompt, so it goes last, as its README asks.
if (Get-Command zoxide -ErrorAction Ignore) {
    # As Omarchy's cd: a folder that exists, else zoxide's best match for the words.
    Invoke-Expression (& { (zoxide init powershell --cmd cd | Out-String) })
}
