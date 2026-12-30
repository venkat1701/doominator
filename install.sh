#!/bin/sh
# Installs doominator for the person who runs this, on macOS or Linux:
#
#   curl -fsSL https://github.com/venkat1701/doominator/releases/latest/download/install.sh | sh
#
# It needs no root. Everything goes in ~/.doominator/app, with a link in
# ~/.local/bin. Settings:
#   DOOM_VERSION   a version such as v0.1.0, instead of the latest
#   DOOM_FROM      another address to download from
#   DOOM_NO_PATH   set it to leave your shell's settings alone
#
# With a teammate's link it also asks to join their team:  | sh -s -- doom1-...
set -eu

REPO=https://github.com/venkat1701/doominator

say() { printf '%s\n' "$*"; }
fail() { say "doominator was not installed: $*" >&2; exit 1; }
has() { command -v "$1" >/dev/null 2>&1; }

target() {
    system=$(uname -s) chip=$(uname -m)
    case $system in
        Darwin)
            # A terminal running under Rosetta says x86_64 on an Apple chip.
            if [ "$(sysctl -n hw.optional.arm64 2>/dev/null || true)" = 1 ]; then chip=arm64; fi
            system=apple-darwin ;;
        Linux) system=unknown-linux-musl ;;
        *) fail "there is no version for $system" ;;
    esac
    case $chip in
        x86_64 | amd64) chip=x86_64 ;;
        aarch64 | arm64) chip=aarch64 ;;
        *) fail "there is no version for $chip processors" ;;
    esac
    say "$chip-$system"
}

download() {
    if has curl; then
        curl -fsSL --retry 3 -o "$2" "$1"
    elif has wget; then
        wget -q -O "$2" "$1"
    else
        fail "install curl or wget first"
    fi || fail "could not download $1"
}

sum() {
    if has sha256sum; then sha256sum "$1"
    elif has shasum; then shasum -a 256 "$1"
    elif has openssl; then openssl dgst -sha256 -r "$1"
    else fail "install sha256sum first, to check the download"
    fi | cut -d ' ' -f 1
}

# Make `doom` work in new terminals.
add_to_path() {
    line="export PATH=\"\$HOME/.local/bin:\$PATH\""
    case ${SHELL:-} in
        */zsh) files=${ZDOTDIR:-$HOME}/.zshrc ;;
        */bash)
            files=$HOME/.bashrc
            # Terminals on macOS read only the first of these that exists.
            for file in "$HOME/.bash_profile" "$HOME/.bash_login" "$HOME/.profile"; do
                if [ -f "$file" ]; then files="$files:$file"; break; fi
            done
            if [ "$files" = "$HOME/.bashrc" ]; then files="$files:$HOME/.profile"; fi ;;
        */fish)
            files=${XDG_CONFIG_HOME:-$HOME/.config}/fish/conf.d/doominator.fish
            line="fish_add_path \"\$HOME/.local/bin\"" ;;
        *) files=$HOME/.profile ;;
    esac
    old=$IFS IFS=:
    for file in $files; do
        IFS=$old
        if ! grep -qF "$line" "$file" 2>/dev/null; then
            mkdir -p "$(dirname "$file")"
            printf '\n# doominator\n%s\n' "$line" >>"$file" || say "Could not write $file."
        fi
    done
    IFS=$old
}

main() {
    link_to=${1:-}
    case $link_to in
        '') ;;
        doom1-*[!0-9a-f]* | doom1-) fail "that link is not whole; copy all of it" ;;
        doom1-*) ;;
        *) fail "\"$link_to\" is not a teammate's link" ;;
    esac
    case $(uname -s) in
        MINGW* | MSYS* | CYGWIN*)
            exec powershell.exe -NoProfile -ExecutionPolicy Bypass -Command \
                "\$env:DOOM_JOIN='$link_to'; irm $REPO/releases/latest/download/install.ps1 | iex" ;;
    esac
    has tar || fail "install tar first"
    has gzip || fail "install gzip first"
    [ -n "${HOME:-}" ] || fail "HOME is not set"

    if [ -n "${DOOM_FROM:-}" ]; then from=$DOOM_FROM
    elif [ -n "${DOOM_VERSION:-}" ]; then from=$REPO/releases/download/$DOOM_VERSION
    else from=$REPO/releases/latest/download
    fi
    # Not in the condition of an `if`, so a failure in there ends this too.
    kind=$(target)
    file=doom-$kind.tar.gz
    home=$HOME/.doominator
    mkdir -p "$home"
    chmod 700 "$home"
    new=$(mktemp -d "$home/new.XXXXXX")
    trap 'rm -rf "$new"' EXIT
    trap 'exit 1' INT TERM HUP

    say "Downloading doominator for $kind"
    download "$from/$file" "$new/$file"
    download "$from/$file.sha256" "$new/sum"
    read -r want _ <"$new/sum" || true
    [ -n "$want" ] && [ "$(sum "$new/$file")" = "$want" ] ||
        fail "the download is damaged; try again"
    mkdir "$new/app"
    tar -xzf "$new/$file" -C "$new/app"
    "$new/app/plugin/bin/doom" --version >/dev/null || fail "it does not run on this computer"

    # Swap the folders, so an update never leaves half of each version.
    if [ -e "$home/app" ]; then mv "$home/app" "$new/old"; fi
    mv "$new/app" "$home/app"

    doom=$home/app/plugin/bin/doom
    link=$HOME/.local/bin/doom
    mkdir -p "$HOME/.local/bin"
    if [ -e "$link" ] && [ ! -L "$link" ]; then
        say "There is another program at $link, so this one is only at $doom."
    else
        ln -sf "$doom" "$link"
        case :$PATH: in
            *":$HOME/.local/bin:"*) ;;
            *) [ -n "${DOOM_NO_PATH:-}" ] || add_to_path ;;
        esac
    fi
    say "Installed $("$doom" --version)"

    if ! has git; then
        say "You also need Git 2.29 or newer."
    else
        version=$(git version | cut -d ' ' -f 3)
        major=${version%%.*} rest=${version#*.} minor=${rest%%.*}
        if [ "$major" -lt 2 ] || { [ "$major" -eq 2 ] && [ "$minor" -lt 29 ]; }; then
            say "Your Git is $version. Update it to 2.29 or newer to share work with your team."
        fi
    fi
    if has claude || [ -x "$HOME/.local/bin/claude" ]; then
        "$doom" setup || say "Then run: $doom setup"
    else
        say "Claude Code was not found. Once it is installed, run: doom setup"
    fi
    if [ -n "$link_to" ]; then
        "$doom" join "$link_to" ||
            say "You are not in the team yet. In a copy of the project, run: $doom join $link_to"
    fi
    say "Start claude in a project and type /doom. If something seems off: doom doctor"
}

# On the last line, so a download that stops halfway does nothing.
main "$@"
