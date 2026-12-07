# Installe la webcam virtuelle Phone to Webcam (ptw_camera.dll). À lancer en administrateur :
#   clic droit sur PowerShell > Exécuter en tant qu'administrateur, puis
#   powershell -ExecutionPolicy Bypass -File scripts\installer-webcam.ps1
#
# La DLL est copiée dans "C:\Program Files\Phone to Webcam" : le service Frame Server de
# Windows, qui la charge, ne peut pas lire les fichiers de ton dossier utilisateur.

param(
    # Chemin de ptw_camera.dll. Par défaut : à côté du script, puis target\release.
    [string]$Dll
)

$ErrorActionPreference = "Stop"

$admin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole(
    [Security.Principal.WindowsBuiltInRole]::Administrator)
if (-not $admin) {
    Write-Error "Lance ce script dans un PowerShell ouvert en administrateur."
}

if (-not $Dll) {
    $candidats = @(
        (Join-Path $PSScriptRoot "ptw_camera.dll"),
        (Join-Path $PSScriptRoot "..\ptw_camera.dll"),
        (Join-Path $PSScriptRoot "..\target\release\ptw_camera.dll")
    )
    $Dll = $candidats | Where-Object { Test-Path $_ } | Select-Object -First 1
}
if (-not $Dll -or -not (Test-Path $Dll)) {
    Write-Error "ptw_camera.dll introuvable. Compile avec 'cargo build --release' ou passe -Dll <chemin>."
}

$destination = Join-Path $env:ProgramFiles "Phone to Webcam"
New-Item -ItemType Directory -Force -Path $destination | Out-Null
$cible = Join-Path $destination "ptw_camera.dll"

# On remplace la DLL sans la désenregistrer : le CLSID ne change pas, et si la copie échoue
# (DLL encore utilisée), l'ancienne version reste installée et utilisable.
try {
    Copy-Item -Force $Dll $cible
} catch {
    Write-Error ("Impossible de remplacer $cible : elle est encore utilisée. Ferme l'application " +
        "Phone to Webcam (et ptw-recepteur) ainsi que les applications qui utilisent la webcam, puis relance ce script.")
}

$p = Start-Process -FilePath regsvr32.exe -ArgumentList "/s", "`"$cible`"" -Wait -PassThru
if ($p.ExitCode -ne 0) {
    Write-Error "regsvr32 a échoué (code $($p.ExitCode))."
}
Write-Host "Webcam virtuelle installée dans $cible"
Write-Host "Lance ensuite ptw-recepteur : la webcam 'Phone to Webcam' apparaît tant qu'il tourne."
