#!/usr/bin/env bash
# Let released macOS programs load LLVM from the directory which Homebrew keeps for one major version.
#
#   scripts/pin-homebrew-llvm.sh MAJOR PROGRAM...
#
# While 23 is the newest, `llvm@23` is another name of `llvm`, and the library says that it lives in `opt/llvm`. With
# LLVM 24 that is another library, and a program which looks there does not start. `opt/llvm@23` is right before and
# after, and its `lib/libLLVM.dylib` too. Run this before anything records the bytes of the program.
set -euo pipefail

if [[ $# -lt 2 || ! "$1" =~ ^[0-9]+$ ]]; then
  echo "usage: scripts/pin-homebrew-llvm.sh MAJOR PROGRAM..." >&2
  exit 2
fi
library="$(brew --prefix)/opt/llvm@$1/lib/libLLVM.dylib"
shift
[[ -e "$library" ]] || { echo "pin-homebrew-llvm: $library is missing" >&2; exit 1; }

loaded() {
  otool -L "$1" | awk 'NR > 1 && $1 ~ /\/libLLVM[^\/]*\.dylib$/ { print $1 }'
}

for program in "$@"; do
  old="$(loaded "$program")"
  [[ "$(printf '%s\n' "$old" | grep -c .)" -eq 1 ]] || {
    echo "pin-homebrew-llvm: $program does not load exactly one LLVM: $old" >&2
    exit 1
  }
  if [[ "$old" != "$library" ]]; then
    install_name_tool -change "$old" "$library" "$program"
    # The signature covered the old name.
    codesign --force --sign - "$program"
  fi
  [[ "$(loaded "$program")" == "$library" ]] || {
    echo "pin-homebrew-llvm: $program still loads another LLVM" >&2
    exit 1
  }
  codesign --verify "$program"
done
