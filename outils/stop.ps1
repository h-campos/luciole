# Arrête Luciole (et son ancien nom, desk-widgets), lancée depuis ce dossier ou depuis son emplacement installé, et rien d'autre.
$lieux = "$(Split-Path $PSScriptRoot)\target\release\luciole.exe", "$env:LOCALAPPDATA\Programs\Luciole\Luciole.exe", "$env:LOCALAPPDATA\Programs\desk-widgets\desk-widgets.exe"
Get-Process Luciole, desk-widgets -ErrorAction SilentlyContinue | Where-Object { $_.Path -in $lieux } | ForEach-Object {
    # En douceur d'abord, pour qu'elle retire son icône près de l'horloge.
    $null = taskkill.exe /PID $_.Id 2>&1
    if (-not $_.WaitForExit(3000)) { Stop-Process $_ -Force }
}
