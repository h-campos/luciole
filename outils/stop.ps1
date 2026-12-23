# Arrête Luciole (et son ancien nom, desk-widgets), lancée depuis ce dossier ou depuis son emplacement installé, et rien d'autre.
$lieux = "$(Split-Path $PSScriptRoot)\target\release\luciole.exe", "$env:LOCALAPPDATA\Programs\Luciole\Luciole.exe", "$env:LOCALAPPDATA\Programs\desk-widgets\desk-widgets.exe"
Get-Process Luciole, desk-widgets -ErrorAction SilentlyContinue | Where-Object { $_.Path -in $lieux } | Stop-Process -Force
