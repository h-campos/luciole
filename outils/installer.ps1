# Installe Luciole : programme et démarrage avec Windows.
#   installer.ps1                 installe la version compilée et la lance
#   installer.ps1 -Desinstaller   remet tout comme avant et supprime le programme
param([switch]$Desinstaller)
$ErrorActionPreference = 'Stop'
$programme = "$env:LOCALAPPDATA\Programs\Luciole"
$exe = "$programme\Luciole.exe"
$donnees = "$env:LOCALAPPDATA\Luciole"
$demarrage = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$raccourci = "$([Environment]::GetFolderPath('Programs'))\Luciole.lnk"
$projet = Split-Path $PSScriptRoot

& "$PSScriptRoot\stop.ps1"

if ($Desinstaller) {
    Remove-ItemProperty $demarrage -Name 'Luciole' -ErrorAction SilentlyContinue
    foreach ($reste in $programme, $donnees, $raccourci) { if (Test-Path $reste) { Remove-Item $reste -Recurse -Force } }
    'Luciole est désinstallée.'
    return
}

$source = "$projet\target\release\luciole.exe"
if (-not (Test-Path $source)) { throw "Rien à installer : lance d'abord « cargo build --release » dans $projet" }

# Reprise de l'installation faite sous l'ancien nom, liens d'agenda compris.
$ancien = "$env:LOCALAPPDATA\desk-widgets"
if ((Test-Path $ancien) -and -not (Test-Path $donnees)) { Move-Item $ancien $donnees }
Remove-ItemProperty $demarrage -Name 'desk-widgets' -ErrorAction SilentlyContinue
if (Test-Path "$env:LOCALAPPDATA\Programs\desk-widgets\desk-widgets.exe") { $ancienProgramme = "$env:LOCALAPPDATA\Programs\desk-widgets" }

# Une mise à jour garde le choix fait dans les paramètres : lancement avec Windows ou non.
$demarrer = -not (Test-Path $exe) -or $null -ne (Get-ItemProperty $demarrage).Luciole

$null = New-Item -ItemType Directory -Force $programme, $donnees
for ($essai = 1; ; $essai++) {
    try { Copy-Item $source $exe -Force; break } catch { if ($essai -ge 10) { throw }; Start-Sleep -Milliseconds 300 }
}
if ($demarrer) { Set-ItemProperty $demarrage -Name 'Luciole' -Value "`"$exe`"" }
# Dans le menu Démarrer, pour la relancer après l'avoir quittée.
$lien = (New-Object -ComObject WScript.Shell).CreateShortcut($raccourci)
$lien.TargetPath = $exe
$lien.Save()
if ($ancienProgramme) { Remove-Item $ancienProgramme -Recurse -Force }

# Par l'Explorateur, comme au démarrage de Windows : le programme ne dépend pas de cette fenêtre.
Start-Process explorer.exe "`"$exe`""
"Installé dans $programme. Lancement avec Windows : $(if ($demarrer) { 'oui' } else { 'non' })."
