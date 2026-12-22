# Désinstalle la webcam virtuelle Phone to Webcam. À lancer en administrateur :
#   powershell -ExecutionPolicy Bypass -File scripts\desinstaller-webcam.ps1

$ErrorActionPreference = "Stop"
$destination = Join-Path $env:ProgramFiles "Phone to Webcam"
$dlls = @(
    @{ Nom = "ptw_camera.dll"; Regsvr32 = "$env:SystemRoot\System32\regsvr32.exe" },
    @{ Nom = "ptw_camera_dshow.dll"; Regsvr32 = "$env:SystemRoot\System32\regsvr32.exe" },
    @{ Nom = "ptw_camera_dshow_32.dll"; Regsvr32 = "$env:SystemRoot\SysWOW64\regsvr32.exe" }
)
$trouvee = $false
foreach ($dll in $dlls) {
    $cible = Join-Path $destination $dll.Nom
    if (-not (Test-Path $cible)) { continue }
    $trouvee = $true
    $p = Start-Process -FilePath $dll.Regsvr32 -ArgumentList "/s", "/u", "`"$cible`"" -Wait -PassThru
    if ($p.ExitCode -ne 0) {
        Write-Error "regsvr32 a échoué pour $cible (code $($p.ExitCode)). As-tu lancé ce script en administrateur ?"
    }
    # La DLL peut rester chargée par le Frame Server ou une application jusqu'au prochain redémarrage.
    try {
        Remove-Item -Force $cible
        Write-Host "$($dll.Nom) désinstallée."
    } catch {
        Write-Host "$($dll.Nom) désenregistrée. Le fichier $cible est encore utilisé : supprime-le après un redémarrage."
    }
}
if (-not $trouvee) {
    Write-Host "Rien à désinstaller dans $destination."
} elseif (-not (Get-ChildItem $destination)) {
    Remove-Item -Force $destination
}
