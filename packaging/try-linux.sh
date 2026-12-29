#!/bin/sh
# Installs doominator on a bare Linux and uses it: try-linux.sh ADDRESS
# Run it as root in a throwaway container.
set -eu
if command -v apk; then apk add -q git
elif command -v apt-get; then apt-get -qq update && apt-get -qq install -y git curl ca-certificates
elif command -v dnf; then dnf -q -y install git tar gzip
elif command -v pacman; then pacman -Sy --noconfirm --quiet --disable-sandbox git
elif command -v zypper; then zypper -q -n install git tar gzip curl
elif command -v xbps-install; then xbps-install -Syu xbps && xbps-install -Sy git curl tar
fi >/dev/null 2>&1
export DOOM_FROM="$1" HOME=/root
SHELL=$(command -v bash || echo /bin/sh)
export SHELL
if command -v curl >/dev/null; then curl -fsSL "$1/install.sh" | sh; else wget -q -O - "$1/install.sh" | sh; fi
# An update goes over the first one.
if command -v curl >/dev/null; then curl -fsSL "$1/install.sh"; else wget -q -O - "$1/install.sh"; fi | sh >/dev/null
# A new terminal finds it, and the update did not add it to a file twice.
"$SHELL" -lc 'doom --version' | grep -q '^doom '
for file in /root/.profile /root/.bashrc /root/.bash_profile; do
    if [ -f "$file" ]; then [ "$(grep -c '^# doominator' "$file")" -le 1 ]; fi
done
PATH=$PATH:/root/.local/bin

mkdir /tmp/shop && cd /tmp/shop
git init -q . && git checkout -q -b main
git config user.name t && git config user.email t@t
printf 'def sign_in(user):\n    return user\n' >auth.py
git add . && git commit -qm start && git checkout -q -b theirs
sed -i 's/sign_in/log_in/' auth.py && git commit -qam rename && git checkout -q main
printf 'from auth import sign_in\n\ndef admin():\n    return sign_in(1)\n' >admin.py
if said=$(doom clash theirs); then echo "missed the clash: $said"; exit 1; fi
case $said in *"moved \`sign_in\`"*) ;; *) echo "said: $said"; exit 1 ;; esac
git init -q --bare /tmp/shared && git remote add origin /tmp/shared && git push -q origin main
minor=$(git version | cut -d . -f 2)
if [ "$minor" -ge 29 ]; then
    doom invite --name Maya | grep -q 'doom1-'
    # The link in the background writes this once it runs.
    for try in 1 2 3 4 5 6 7 8 9 10; do [ -f .git/doom/status ] || sleep 1; done
    [ -f .git/doom/status ] || { echo "the background link did not start"; exit 1; }
    doom sync --json >/dev/null
    doom leave >/dev/null
    doom join --through-git --name Maya >/dev/null
    doom sync --json >/dev/null
fi
. /etc/os-release
echo "PASS $PRETTY_NAME, $(uname -m), $(git version)"
