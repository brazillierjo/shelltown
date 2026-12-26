#!/bin/zsh
# Fails when a binary imports a system symbol that is newer than the oldest macOS the app runs on.
#
#   scripts/check-min-macos.sh <min-version> <binary>...
#
# Rust does not check availability: a `libc::` call to a function added in a later macOS links fine against the current SDK, and
# on an older macOS the call finds no function (the engine crashed at its first spawn on macOS 15, jumping to address 0). The
# SDK's headers carry each symbol's availability: every symbol the binary imports, weak ones included (Rust never guards them), is
# referenced from C at the minimum version, and clang names those that are newer. A symbol none of the headers below declares
# cannot be checked, and fails too: its header belongs in HEADERS (or, for one the compiler or the linker adds, in INTERNAL).
set -euo pipefail

if (( $# < 2 )); then
  print -u2 "usage: scripts/check-min-macos.sh <min-version> <binary>..."
  exit 2
fi
MIN=$1
shift

HEADERS=(
  CommonCrypto/CommonRandom.h CoreFoundation/CoreFoundation.h Security/Security.h crt_externs.h dirent.h dispatch/dispatch.h
  dlfcn.h errno.h fcntl.h iconv.h libproc.h mach-o/dyld.h mach/mach_time.h malloc/malloc.h math.h netdb.h poll.h pthread.h
  pwd.h sched.h signal.h spawn.h stdio.h stdlib.h string.h sys/event.h sys/ioctl.h sys/mman.h sys/mount.h sys/random.h
  sys/resource.h sys/socket.h sys/stat.h sys/sysctl.h sys/time.h sys/uio.h sys/wait.h sys/xattr.h time.h unistd.h unwind.h
  util.h
)
# Not checked: imported by the compiler's and the linker's own output (declared in no header), or known to be exported.
INTERNAL=(
  ___memcpy_chk ___memmove_chk ___memset_chk ___stack_chk_fail ___stack_chk_guard ___strlcat_chk ___strlcpy_chk __tlv_atexit
  __tlv_bootstrap dyld_stub_binder
  # Marked unavailable by unwind.h (unimplemented on macOS), yet exported by libunwind on every version: Rust's unwinder imports them.
  __Unwind_GetDataRelBase __Unwind_GetTextRelBase
)

failed=0
for bin in "$@"; do
  [[ -f $bin ]] || { print -u2 "ERROR: $bin does not exist"; exit 1; }
  # `nm -m`: "(undefined) external _name (from lib)", "(undefined [lazy bound]) external …" from an older linker, or
  # "(undefined) weak external …" for a weak import.
  symbols=(${(f)"$(nm -m "$bin" | awk '/\(undefined/ {
    for (i = 1; i < NF; i++) if ($i == "external") { print $(i + 1); break } }' | sort -u)"})
  names=()
  unchecked=()
  for symbol in $symbols; do
    (( ${INTERNAL[(Ie)$symbol]} )) && continue
    # `_realpath$DARWIN_EXTSN` is a variant of `realpath`: its availability is the function's.
    name=${${symbol#_}%%\$*}
    if [[ $name =~ '^[A-Za-z_][A-Za-z0-9_]*$' ]]; then names+=$name; else unchecked+=$symbol; fi
  done
  out=$({
    for header in $HEADERS; print "#include <$header>"
    print 'void shelltown_check(void) {'
    for name in $names; print "  (void)&$name;"
    print '}'
  } | xcrun clang -x c -fsyntax-only -arch arm64 -mmacosx-version-min="$MIN" -ferror-limit=0 - 2>&1 || true)
  # The only errors expected are the undeclared names, listed below. Any other one (no compiler, a missing header, a symbol
  # macOS marks unavailable) means a symbol was not checked, or cannot be loaded.
  if print -r -- "$out" | grep 'error:' | grep -vqE "undeclared identifier|implicit declaration of function"; then
    print -u2 -r -- "$out"
    print -u2 "ERROR: ${bin:t}: the check failed (above), its imports are not proven available on macOS $MIN"
    exit 1
  fi
  newer=(${(f)"$(print -r -- "$out" | grep -o "'[A-Za-z0-9_]*' is only available on macOS [0-9.]* or newer" | sort -u || true)"})
  unchecked+=(${(f)"$(print -r -- "$out" \
    | sed -nE "s/.*(undeclared identifier|implicit declaration of function) '([A-Za-z0-9_]*)'.*/\2/p" | sort -u)"})
  if (( ${#newer} )); then
    failed=1
    print -u2 "ERROR: ${bin:t} needs a macOS newer than $MIN, it would crash calling these on an older one:"
    for line in $newer; print -u2 "  $line"
  fi
  if (( ${#unchecked} )); then
    failed=1
    print -u2 "ERROR: ${bin:t}: cannot check ${(j:, :)unchecked}, declared in none of the headers of scripts/check-min-macos.sh"
  fi
done
exit $failed
