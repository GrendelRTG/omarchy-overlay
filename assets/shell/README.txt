starship.toml is Omarchy's prompt (config/starship.toml in
https://github.com/basecamp/omarchy), and omarchy.ps1 brings the aliases and tools of
Omarchy's default/bash setup to PowerShell 7. Omarchy is Copyright (c) David Heinemeier
Hansson, MIT License; the full license text is packaging/OMARCHY-LICENSE.txt.
Appearance > PowerShell setup copies both into the profile folder and adds one line to
PowerShell 7's profile that loads omarchy.ps1 (src/shell_profile.rs).
