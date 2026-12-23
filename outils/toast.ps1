# Notifications de test silencieuses (aucun pop-up), émises au nom de Windows PowerShell.
#   powershell.exe -File toast.ps1 envoyer "Titre" "Texte" "site.com"    ou    toast.ps1 effacer
param([string]$Action, [string]$Titre, [string]$Texte, [string]$Origine)
[void][Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime]
[void][Windows.Data.Xml.Dom.XmlDocument, Windows.Data.Xml.Dom.XmlDocument, ContentType = WindowsRuntime]
$app = '{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\WindowsPowerShell\v1.0\powershell.exe'
if ($Action -eq 'effacer') { [Windows.UI.Notifications.ToastNotificationManager]::History.Clear($app); return }
$e = { param($s) [Security.SecurityElement]::Escape($s) }
$xml = New-Object Windows.Data.Xml.Dom.XmlDocument
$xml.LoadXml("<toast><visual><binding template='ToastGeneric'><text>$(& $e $Titre)</text><text>$(& $e $Texte)</text><text placement='attribution'>$(& $e $Origine)</text></binding></visual><audio silent='true'/></toast>")
$toast = New-Object Windows.UI.Notifications.ToastNotification $xml
$toast.SuppressPopup = $true
[Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier($app).Show($toast)
