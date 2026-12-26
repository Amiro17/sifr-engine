#!/bin/sh
# Installs the sifr command on macOS and Linux:
#
#   curl -fsSL https://engine.sifrstudio.app/install.sh | sh
#
# It downloads the latest release from GitHub, checks it, puts it in ~/.sifr
# and adds that folder to PATH in your shell's start-up file. Nothing runs as
# root. To remove it, delete ~/.sifr and that line.
#
#   SIFR_INSTALL   another folder
#   SIFR_NO_PATH   1 to leave the start-up file alone
#   SIFR_DOWNLOAD  another address to download from
set -eu

fail() { echo "sifr: $1" >&2; exit 1; }

# All of it is read before any of it runs, in case the download stops halfway.
main() {
  from=${SIFR_DOWNLOAD:-https://github.com/Amiro17/sifr-engine/releases/latest/download}
  to=${SIFR_INSTALL:-$HOME/.sifr}

  case "$(uname -s)" in
    Darwin) system=macos ;;
    Linux) system=linux ;;
    *) fail "there is no download for $(uname -s). On Windows, run in PowerShell: irm https://engine.sifrstudio.app/install.ps1 | iex" ;;
  esac
  case "$(uname -m)" in
    arm64 | aarch64) chip=arm64 ;;
    x86_64 | amd64) chip=x64 ;;
    *) fail "there is no download for $(uname -m). Build it from source: https://engine.sifrstudio.app/guide/install/" ;;
  esac
  # A shell running under Rosetta says x86_64 on Apple silicon.
  if [ "$system" = macos ] && [ "$(sysctl -n hw.optional.arm64 2>/dev/null || echo 0)" = 1 ]; then chip=arm64; fi
  file=sifr-$system-$chip.tar.gz

  if command -v curl >/dev/null; then
    get() { curl -fsSL --retry 3 "$1" -o "$2"; }
  elif command -v wget >/dev/null; then
    get() { wget -q "$1" -O "$2"; }
  else
    fail "curl or wget is needed"
  fi

  work=$(mktemp -d)
  trap 'rm -rf "$work"' EXIT
  echo "Downloading $file"
  get "$from/$file" "$work/$file" || fail "could not download $from/$file"
  get "$from/SHA256SUMS" "$work/SHA256SUMS" || fail "could not download $from/SHA256SUMS"
  want=$(awk -v f="$file" '$2 == f { print $1 }' "$work/SHA256SUMS")
  if command -v sha256sum >/dev/null; then
    got=$(sha256sum "$work/$file" | cut -d ' ' -f 1)
  else
    got=$(shasum -a 256 "$work/$file" | cut -d ' ' -f 1)
  fi
  [ -n "$want" ] && [ "$want" = "$got" ] || fail "the download is damaged. Try again."

  tar -xzf "$work/$file" -C "$work"
  "$work/sifr/sifr" --version >/dev/null || fail "the program does not start on this computer. Please report it: https://github.com/Amiro17/sifr-engine/issues"
  mkdir -p "$to"
  # Moved into place, so a sifr that is running now is not disturbed.
  for f in "$work"/sifr/*; do
    cp "$f" "$to/.new"
    mv -f "$to/.new" "$to/${f##*/}"
  done
  echo "Installed $("$to/sifr" --version) in $to"

  again=
  case ":$PATH:" in
    *":$to:"*) ;;
    *)
      again=1
      # shellcheck disable=SC2016 # the shell expands PATH later
      line="export PATH=\"$to:\$PATH\""
      case "${SHELL##*/}" in
        zsh) rc=${ZDOTDIR:-$HOME}/.zshrc ;;
        bash) if [ "$system" = macos ]; then rc=$HOME/.bash_profile; else rc=$HOME/.bashrc; fi ;;
        fish) rc=${XDG_CONFIG_HOME:-$HOME/.config}/fish/config.fish; line="fish_add_path \"$to\"" ;;
        *) rc=$HOME/.profile ;;
      esac
      if [ "${SIFR_NO_PATH:-}" = 1 ]; then
        echo "PATH was left alone."
      elif ! grep -qsF "$line" "$rc"; then
        mkdir -p "$(dirname "$rc")"
        printf '\n# sifr\n%s\n' "$line" >>"$rc"
        echo "Added it to PATH in $rc"
      fi
      ;;
  esac

  echo
  if [ "$again" = 1 ] && [ "${SIFR_NO_PATH:-}" = 1 ]; then
    echo "Make your first animation: \"$to/sifr\" demo"
  elif [ -n "$again" ]; then
    echo "Open a new terminal, then make your first animation:"
    echo "  sifr demo"
    echo "Or in this one: \"$to/sifr\" demo"
  else
    echo "Make your first animation:"
    echo "  sifr demo"
  fi
  if ! command -v ffmpeg >/dev/null; then
    echo
    echo "GIFs work now. For MP4 videos, install FFmpeg too:"
    if [ "$system" = macos ]; then echo "  brew install ffmpeg"
    elif command -v apt-get >/dev/null; then echo "  sudo apt install ffmpeg"
    elif command -v dnf >/dev/null; then echo "  sudo dnf install ffmpeg-free"
    elif command -v pacman >/dev/null; then echo "  sudo pacman -S ffmpeg"
    else echo "  https://ffmpeg.org/download.html"; fi
  fi
}

main
