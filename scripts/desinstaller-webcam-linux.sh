#!/bin/sh
# Retire la webcam virtuelle « Phone to Webcam » sous Linux.
# Le paquet v4l2loopback reste installé (d'autres logiciels, comme OBS, peuvent s'en servir).
set -eu
if [ "$(id -u)" -ne 0 ]; then
    echo "Lance ce script avec sudo." >&2
    exit 1
fi
rm -f /etc/modprobe.d/phone-to-webcam.conf /etc/modules-load.d/phone-to-webcam.conf
modprobe -r v4l2loopback 2>/dev/null || echo "Module encore utilisé : il sera retiré au redémarrage."
echo "Webcam « Phone to Webcam » retirée."
