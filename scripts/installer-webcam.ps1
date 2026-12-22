# Installe la webcam virtuelle Phone to Webcam. À lancer en administrateur :
#   clic droit sur PowerShell > Exécuter en tant qu'administrateur, puis
#   powershell -ExecutionPolicy Bypass -File scripts\installer-webcam.ps1
#
# Windows 11 : ptw_camera.dll. Windows 10 : ptw_camera_dshow.dll (webcam DirectShow), et sa
# version 32 bits pour les applications 32 bits.
#
# Les DLL sont copiées dans "C:\Program Files\Phone to Webcam" : le service Frame Server de
# Windows et les applications des autres utilisateurs ne peuvent pas lire ton dossier utilisateur.

param(
    # Chemin de la DLL 64 bits. Par défaut : à côté du script, puis target\release.
    [string]$Dll,
    # Installe la webcam DirectShow même sous Windows 11 (pour l'essayer).
    [switch]$DirectShow
)

$ErrorActionPreference = "Stop"

$admin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole(
    [Security.Principal.WindowsBuiltInRole]::Administrator)
if (-not $admin) {
    Write-Error "Lance ce script dans un PowerShell ouvert en administrateur."
}

# MFCreateVirtualCamera, utilisée par ptw_camera.dll, existe depuis Windows 11 (build 22000).
$directShowVoulu = $DirectShow -or [Environment]::OSVersion.Version.Build -lt 22000
$destination = Join-Path $env:ProgramFiles "Phone to Webcam"

function Find-Dll([string[]]$Candidats) {
    $Candidats | ForEach-Object { Join-Path $PSScriptRoot $_ } | Where-Object { Test-Path $_ } | Select-Object -First 1
}

function Install-Dll([string]$Source, [string]$Nom, [string]$Regsvr32) {
    New-Item -ItemType Directory -Force -Path $destination | Out-Null
    $cible = Join-Path $destination $Nom
    # On remplace la DLL sans la désenregistrer : le CLSID ne change pas, et si la copie échoue
    # (DLL encore utilisée), l'ancienne version reste installée et utilisable.
    try {
        Copy-Item -Force $Source $cible
    } catch {
        Write-Error ("Impossible de remplacer $cible : elle est encore utilisée. Ferme l'application " +
            "Phone to Webcam (et ptw-recepteur) ainsi que les applications qui utilisent la webcam, puis relance ce script.")
    }
    $p = Start-Process -FilePath $Regsvr32 -ArgumentList "/s", "`"$cible`"" -Wait -PassThru
    if ($p.ExitCode -ne 0) {
        Write-Error "regsvr32 a échoué pour $cible (code $($p.ExitCode))."
    }
    Write-Host "Webcam virtuelle installée dans $cible"
}

$nom = if ($directShowVoulu) { "ptw_camera_dshow.dll" } else { "ptw_camera.dll" }
if (-not $Dll) {
    $Dll = Find-Dll $nom, "..\$nom", "..\target\release\$nom"
}
if (-not $Dll -or -not (Test-Path $Dll)) {
    Write-Error "$nom introuvable. Compile avec 'cargo build --release' ou passe -Dll <chemin>."
}
Install-Dll $Dll $nom "$env:SystemRoot\System32\regsvr32.exe"

if ($directShowVoulu) {
    $nom32 = "ptw_camera_dshow_32.dll"
    $dll32 = Find-Dll $nom32, "..\$nom32", "..\target\i686-pc-windows-msvc\release\ptw_camera_dshow.dll"
    if ($dll32) {
        Install-Dll $dll32 $nom32 "$env:SystemRoot\SysWOW64\regsvr32.exe"
    } else {
        Write-Warning ("Version 32 bits introuvable : les applications 32 bits ne verront pas la webcam. Pour la compiler : " +
            "rustup target add i686-pc-windows-msvc ; cargo build --release -p ptw_camera_dshow --target i686-pc-windows-msvc")
    }
    Write-Host "La webcam 'Phone to Webcam' est dans la liste des caméras. Redémarre les applications déjà ouvertes."
} else {
    Write-Host "Lance ensuite ptw-recepteur : la webcam 'Phone to Webcam' apparaît tant qu'il tourne."
}
