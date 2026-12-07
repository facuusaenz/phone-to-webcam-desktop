# Désinstalle la webcam virtuelle Phone to Webcam. À lancer en administrateur :
#   powershell -ExecutionPolicy Bypass -File scripts\desinstaller-webcam.ps1

$ErrorActionPreference = "Stop"
$destination = Join-Path $env:ProgramFiles "Phone to Webcam"
$cible = Join-Path $destination "ptw_camera.dll"
if (Test-Path $cible) {
    & regsvr32.exe /s /u $cible | Out-Null
    # La DLL peut rester chargée par le service Frame Server jusqu'au prochain redémarrage.
    try {
        Remove-Item -Force $cible
        Remove-Item -Force $destination -ErrorAction SilentlyContinue
        Write-Host "Webcam virtuelle désinstallée."
    } catch {
        Write-Host "Webcam désenregistrée. Le fichier $cible est encore utilisé : supprime-le après un redémarrage."
    }
} else {
    Write-Host "Rien à désinstaller : $cible n'existe pas."
}
