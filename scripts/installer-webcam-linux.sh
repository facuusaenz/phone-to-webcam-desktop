#!/bin/sh
# Installe la webcam virtuelle « Phone to Webcam » sous Linux (module v4l2loopback).
# À lancer une fois : sudo sh scripts/installer-webcam-linux.sh
set -eu

NOM="Phone to Webcam"
NUMERO=10   # /dev/video10

if [ "$(id -u)" -ne 0 ]; then
    echo "Lance ce script avec sudo." >&2
    exit 1
fi

if ! modinfo v4l2loopback >/dev/null 2>&1; then
    echo "Installation de v4l2loopback..."
    if command -v apt-get >/dev/null; then
        apt-get install -y v4l2loopback-dkms
    elif command -v dnf >/dev/null; then
        # Fedora : paquet fourni par RPM Fusion (free).
        dnf install -y v4l2loopback || dnf install -y akmod-v4l2loopback
    elif command -v pacman >/dev/null; then
        pacman -S --needed --noconfirm v4l2loopback-dkms
    elif command -v zypper >/dev/null; then
        zypper install -y v4l2loopback-kmp-default
    else
        echo "Gestionnaire de paquets inconnu : installe v4l2loopback à la main." >&2
        exit 1
    fi
fi

# Options gardées au redémarrage. exclusive_caps=1 : Chrome et les applications de
# visio ne voient la webcam que lorsqu'elle reçoit des images.
echo "options v4l2loopback video_nr=$NUMERO card_label=\"$NOM\" exclusive_caps=1" \
    > /etc/modprobe.d/phone-to-webcam.conf
echo "v4l2loopback" > /etc/modules-load.d/phone-to-webcam.conf

# Rechargement avec ces options (échoue si une application utilise déjà une webcam v4l2loopback).
modprobe -r v4l2loopback 2>/dev/null || true
modprobe v4l2loopback

echo "Webcam « $NOM » prête : /dev/video$NUMERO"
echo "Si l'ouverture échoue (droits), ajoute ton compte au groupe video : sudo usermod -aG video \$USER"
