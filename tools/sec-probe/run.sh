#!/bin/zsh
# macOS security probe. Everything is built and run in a temporary folder.
# No setting is modified, no system prompt is triggered: state reads only.
# Usage: SHELLTOWN_SIGN_ID=<fingerprint> tools/sec-probe/run.sh [sections...]
# Sections: pair contrainte memoire lecture tcc falsif calque web   (all by default)
# Two tests opened real authentication dialogs on November 7, 2026:
#  - a debugger on a non-hardened target (hence SONDE_DIALOGUES, disabled by default);
#  - a keychain read without permission, even with kSecUseAuthenticationUIFail (fixed in tccprobe).
set -u
HERE=${0:A:h}
SIGN=${SHELLTOWN_SIGN_ID:?set SHELLTOWN_SIGN_ID}
WORK=$(mktemp -d)
# These binaries carry the real signing identity, and some of them the app's real identifier.
# At the end, they are emptied: no signed attack binary remains in the temporary folder.
neutralise() { find "$WORK" -type f -perm +111 -exec sh -c ': > "$1"' _ {} \; 2>/dev/null; find "$WORK" -type f -name '*.dylib' -exec sh -c ': > "$1"' _ {} \; 2>/dev/null }
trap neutralise EXIT
SECTIONS=(${@:-pair contrainte memoire lecture tcc falsif calque web})
has() { [[ ${SECTIONS[(ie)$1]} -le ${#SECTIONS} ]] }
say() { print -r -- "$@" }
h1() { say ""; say "=== $1" }

build_small() { # name ROLE [options]
  local name=$1 role=$2; shift 2
  clang -O1 -Wall -D"ROLE_$role" "$HERE/small.c" -o "$WORK/$name" "$@"
}
sign_id() { # file identifier [options]
  local f=$1 id=$2; shift 2
  timeout 40 codesign -f -s "$SIGN" --timestamp=none -i "$id" "$@" "$f" 2>/dev/null
}
sign_adhoc() { local f=$1 id=$2; shift 2; codesign -f -s - -i "$id" "$@" "$f" 2>/dev/null }

clang -O1 -Wall -framework Security -framework CoreFoundation -lbsm "$HERE/peertoken.c" -o "$WORK/peertoken" || exit 1
build_small target target
sign_id "$WORK/target" app.shelltown.probe.target -o runtime || { say "signing impossible without a prompt"; exit 1 }
DR=$(codesign -d -r- "$WORK/target" 2>&1 | sed -n 's/^designated => //p')
CD=$(codesign -dvvv "$WORK/target" 2>&1 | sed -n 's/^CDHash=//p')
TEAM=$(codesign -dv "$WORK/target" 2>&1 | sed -n 's/^TeamIdentifier=//p')
REQ_CD="cdhash H\"$CD\""

if has pair; then
  # The attacker has the same identity: its signed copy passes the identity requirement.
  cp "$WORK/peertoken" "$WORK/peertoken_cle"
  sign_id "$WORK/peertoken_cle" app.shelltown.probe.target -o runtime
  S="$WORK/s.sock"

  run_server() { # title requirement attacker scenario [target]
    local title=$1 req=$2 who=$3 scen=$4 tgt=${5:-}
    say "--- $title"
    "$WORK/peertoken" server "$S" "$req" 350 & local srv=$!
    sleep 0.1
    "$who" attack "$S" "$scen" $tgt >/dev/null 2>&1 &
    local atk=$!
    wait $srv
    kill $atk 2>/dev/null; wait $atk 2>/dev/null
  }
  run_client() { # title requirement attacker scenario [target]
    local title=$1 req=$2 who=$3 scen=$4 tgt=${5:-}
    say "--- $title"
    "$who" fakeserver "$S" "$scen" $tgt >/dev/null 2>&1 &
    local atk=$!
    sleep 0.15
    "$WORK/peertoken" client "$S" "$req" 350
    kill $atk 2>/dev/null; wait $atk 2>/dev/null
  }

  h1 "A. The server judges a client (Apple Development identity requirement)"
  run_server "A1 direct ad hoc client" "$DR" "$WORK/peertoken" direct
  run_server "A2 connection, then exec of the signed binary, accomplice on the same socket" "$DR" "$WORK/peertoken" exec_puis_complice "$WORK/target"
  run_server "A3 writes the message, then exec of the signed binary" "$DR" "$WORK/peertoken" ecrit_puis_exec "$WORK/target"
  run_server "A4 accomplice answers the challenge, then execs too" "$DR" "$WORK/peertoken" complice_puis_exec "$WORK/target"
  run_server "A5 attacker's binary signed with the same identity and the same identifier" "$DR" "$WORK/peertoken_cle" direct
  run_server "A6 the same, requirement pinned by cdhash" "$REQ_CD" "$WORK/peertoken_cle" direct
  run_server "A7 exec of the real binary, requirement pinned by cdhash, accomplice" "$REQ_CD" "$WORK/peertoken" exec_puis_complice "$WORK/target"
  run_server "A8 writes then exec of the real binary, requirement pinned by cdhash" "$REQ_CD" "$WORK/peertoken" ecrit_puis_exec "$WORK/target"

  h1 "B. The hook judges the server (fake engine)"
  run_client "B1 ad hoc fake engine" "$DR" "$WORK/peertoken" direct
  run_client "B2 fake engine: accept, exec of the signed binary, accomplice" "$DR" "$WORK/peertoken" exec_puis_complice "$WORK/target"
  run_client "B3 fake engine: accept, writes, exec of the signed binary" "$DR" "$WORK/peertoken" ecrit_puis_exec "$WORK/target"
  run_client "B4 fake engine: listen, exec of the signed binary, accomplice accepts later" "$DR" "$WORK/peertoken" ecoute_puis_exec "$WORK/target"
  run_client "B5 fake engine signed with the same identity" "$DR" "$WORK/peertoken_cle" direct
  run_client "B6 the same, requirement pinned by cdhash" "$REQ_CD" "$WORK/peertoken_cle" direct
  run_client "B7 exec of the real binary, cdhash pinning, accomplice" "$REQ_CD" "$WORK/peertoken" exec_puis_complice "$WORK/target"

  h1 "B bis. Socketpair: the inherited socket is a protection only if the attacker does not have the descriptor"
  say "--- the attacker creates the pair, gives one end to the judge, then execs the signed binary"
  "$WORK/peertoken" paire "$DR" "$WORK/target"

  h1 "C. Theft of a live server's path (same user, 0600 permissions)"
  python3 -I - "$S" <<'PY' &
import os,socket,sys,time
p=sys.argv[1]
try: os.unlink(p)
except OSError: pass
s=socket.socket(socket.AF_UNIX); s.bind(p); s.listen(1); os.chmod(p,0o600); s.settimeout(1.5)
print("  legitimate server listening, permissions", oct(os.stat(p).st_mode & 0o777))
try:
    s.accept(); print("  legitimate server: connection received")
except socket.timeout:
    print("  legitimate server: still alive, receives nothing anymore")
PY
  srv=$!
  sleep 0.3
  "$WORK/peertoken" squat "$S" &
  sq=$!
  sleep 0.2
  python3 -I -c "import socket,sys;s=socket.socket(socket.AF_UNIX);s.connect(sys.argv[1]);s.close()" "$S"
  wait $sq; wait $srv
fi

if has contrainte; then
  h1 "D. Launch constraints on an Apple Development signature"
  cat > "$WORK/parent.plist" <<PL
<?xml version="1.0" encoding="UTF-8"?><!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict><key>team-identifier</key><string>$TEAM</string><key>signing-identifier</key><string>app.shelltown.probe.host</string></dict></plist>
PL
  build_small host host
  sign_id "$WORK/host" app.shelltown.probe.host -o runtime
  HCD=$(codesign -dvvv "$WORK/host" 2>&1 | sed -n 's/^CDHash=//p')
  cat > "$WORK/parent-cd.plist" <<PL
<?xml version="1.0" encoding="UTF-8"?><!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict><key>cdhash</key><data>$(print -n "$HCD" | xxd -r -p | base64)</data></dict></plist>
PL
  build_small target_lc target
  sign_id "$WORK/target_lc" app.shelltown.probe.target -o runtime --launch-constraint-parent "$WORK/parent.plist" || say "signing with constraint impossible"
  build_small target_lccd target
  sign_id "$WORK/target_lccd" app.shelltown.probe.target -o runtime --launch-constraint-parent "$WORK/parent-cd.plist" || say "signing with cdhash constraint impossible"
  cp "$WORK/host" "$WORK/host_adhoc"; sign_adhoc "$WORK/host_adhoc" app.shelltown.probe.host
  clang -O0 -DROLE_host -DPAD=1 "$HERE/small.c" -o "$WORK/host_cle"; sign_id "$WORK/host_cle" app.shelltown.probe.host -o runtime
  say "legitimate host cdhash and attacker host cdhash differ: $([[ $(codesign -dvvv "$WORK/host_cle" 2>&1 | sed -n 's/^CDHash=//p') != $HCD ]] && echo yes || echo no)"
  zmodload zsh/datetime 2>/dev/null
  direct() { local f=$1; ( "$f" ) >/dev/null 2>&1; local rc=$?; say "  direct launch from the shell: code $rc$([[ $rc -ge 128 ]] && echo " (signal $((rc-128)))")" }
  say "--- target constrained by identity (team + parent identifier)"
  direct "$WORK/target_lc"
  say "  legitimate host        : $("$WORK/host" "$WORK/target_lc")"
  say "  ad hoc host            : $("$WORK/host_adhoc" "$WORK/target_lc")"
  say "  host signed by the key : $("$WORK/host_cle" "$WORK/target_lc")"
  cp "$WORK/host" "$WORK/host_autre_id"; sign_id "$WORK/host_autre_id" app.shelltown.probe.autre -o runtime
  say "  same team, other id    : $("$WORK/host_autre_id" "$WORK/target_lc")"
  say "--- target constrained by the parent's cdhash"
  direct "$WORK/target_lccd"
  say "  legitimate host        : $("$WORK/host" "$WORK/target_lccd")"
  say "  host signed by the key : $("$WORK/host_cle" "$WORK/target_lccd")"
  say "--- exec of the constrained binary by the attacker"
  S="$WORK/s2.sock"
  "$WORK/peertoken" server "$S" "$DR" 350 & srv=$!
  sleep 0.1
  "$WORK/peertoken" attack "$S" exec_puis_complice "$WORK/target_lc" >/dev/null 2>&1 & atk=$!
  wait $srv; kill $atk 2>/dev/null; wait $atk 2>/dev/null
  say "--- shelltown-hook constrained to the claude parent (Anthropic team)"
  cat > "$WORK/parent-claude.plist" <<PL
<?xml version="1.0" encoding="UTF-8"?><!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict><key>team-identifier</key><string>Q6L2SF6YDW</string></dict></plist>
PL
  build_small hookwho_lc hookwho
  sign_id "$WORK/hookwho_lc" app.shelltown.probe.hook -o runtime --launch-constraint-parent "$WORK/parent-claude.plist"
  direct "$WORK/hookwho_lc"
fi

if has memoire; then
  h1 "E. Reading and injection between processes of the same user"
  say "DevToolsSecurity: $(DevToolsSecurity -status 2>&1)"
  cat > "$WORK/gta.plist" <<PL
<?xml version="1.0" encoding="UTF-8"?><!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict><key>com.apple.security.get-task-allow</key><true/></dict></plist>
PL
  cat > "$WORK/dbg.plist" <<PL
<?xml version="1.0" encoding="UTF-8"?><!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict><key>com.apple.security.cs.debugger</key><true/></dict></plist>
PL
  for v in adhoc_sans_runtime id_sans_runtime id_runtime id_runtime_gta; do build_small "mem_$v" memtarget; done
  sign_adhoc "$WORK/mem_adhoc_sans_runtime" app.shelltown.probe.mem
  sign_id "$WORK/mem_id_sans_runtime" app.shelltown.probe.mem
  sign_id "$WORK/mem_id_runtime" app.shelltown.probe.mem -o runtime
  sign_id "$WORK/mem_id_runtime_gta" app.shelltown.probe.mem -o runtime --entitlements "$WORK/gta.plist"
  build_small tfp tfp
  cp "$WORK/tfp" "$WORK/tfp_dbg"; sign_adhoc "$WORK/tfp_dbg" app.shelltown.probe.tfp -o runtime --entitlements "$WORK/dbg.plist"
  build_small evil_team.dylib evildylib -dynamiclib; sign_id "$WORK/evil_team.dylib" app.shelltown.probe.evil
  build_small evil_adhoc.dylib evildylib -dynamiclib; sign_adhoc "$WORK/evil_adhoc.dylib" app.shelltown.probe.evil
  # A fresh target per test: a debugger killed by the timeout takes its target with it.
  fresh() { # variante -> pid, addr, len
    local v=$1
    out="$WORK/mem_$v.out"
    SHELLTOWN_FAUX_SECRET_ENV=valeur-factice-env "$WORK/mem_$v" argument-factice-secret > "$out" & pid=$!
    sleep 0.25
    read -r addr len < "$out"
  }
  done_pid() { kill $pid 2>/dev/null; wait $pid 2>/dev/null }
  for v in adhoc_sans_runtime id_sans_runtime id_runtime id_runtime_gta; do
    say "--- target $v"
    fresh $v
    say "  ps, arguments visible  : $(ps -o command= -p $pid | grep -q argument-factice-secret && echo yes || echo no)"
    say "  ps, environment seen   : $(ps eww -o command= -p $pid | grep -q valeur-factice-env && echo yes || echo no)"
    say "  lsof, descriptors seen : $(lsof -p $pid 2>/dev/null | wc -l | tr -d ' ') lines"
    say "  tfp without entitlement: $(timeout 8 "$WORK/tfp" $pid $addr $len 2>&1)"
    done_pid
    # A debugger on a non-hardened target can open an authentication dialog: only on request.
    if [[ $v == id_runtime || -n ${SONDE_DIALOGUES:-} ]]; then
      fresh $v
      r=$(timeout 8 "$WORK/tfp_dbg" $pid $addr $len 2>&1); rc=$?
      say "  tfp cs.debugger ad hoc : ${r:-no response, code $rc (waiting for authorization)}"
      done_pid; fresh $v
      lldb_out=$(timeout 12 lldb --batch -p $pid -o "process status" -o "detach" 2>&1); rc=$?
      say "  lldb                   : $(print -r -- "$lldb_out" | grep -qE 'stopped|Process [0-9]+ detached' && echo ATTACHED || print -r -- "$lldb_out" | grep -iE 'error|not allowed' | head -1 | cut -c1-120 | grep . || echo "no response, code $rc")"
      done_pid; fresh $v
      vm=$(timeout 10 vmmap $pid 2>&1); rc=$?
      say "  vmmap                  : $(print -r -- "$vm" | grep -q '__TEXT' && echo READ || print -r -- "$vm" | grep -iE 'cannot|not |fail' | head -1 | cut -c1-120 | grep . || echo "no response, code $rc")"
      done_pid; fresh $v
      smp=$(timeout 10 sample $pid 1 -f "$WORK/sample_$v.txt" 2>&1); rc=$?
      say "  sample                 : $([[ -s "$WORK/sample_$v.txt" ]] && echo READ || print -r -- "$smp" | grep -iE 'cannot|not |fail' | head -1 | cut -c1-120 | grep . || echo "no response, code $rc")"
      done_pid
    else
      say "  debuggers              : not tried without SONDE_DIALOGUES=1 (may open an authentication dialog)"
    fi
    rm -f "$WORK/w.txt"
    # Without `timeout` or `env`: a system binary loses the DYLD_ variables and does not pass them on.
    WITNESS="$WORK/w.txt" DYLD_INSERT_LIBRARIES="$WORK/evil_team.dylib" "$WORK/mem_$v" >/dev/null 2>&1 & pid=$!; sleep 0.3; done_pid
    say "  DYLD_INSERT, same team   : $([[ -f "$WORK/w.txt" ]] && echo LOADED || echo ignored)"
    rm -f "$WORK/w.txt"
    WITNESS="$WORK/w.txt" DYLD_INSERT_LIBRARIES="$WORK/evil_adhoc.dylib" "$WORK/mem_$v" >/dev/null 2>&1 & pid=$!; sleep 0.3; done_pid
    say "  DYLD_INSERT, ad hoc      : $([[ -f "$WORK/w.txt" ]] && echo LOADED || echo ignored)"
  done
  build_small dl dlopen; sign_id "$WORK/dl" app.shelltown.probe.dl -o runtime
  say "--- library validation, hardened binary"
  say "  ad hoc dylib      : $(WITNESS="$WORK/w.txt" "$WORK/dl" "$WORK/evil_adhoc.dylib")"
  say "  same-team dylib   : $(WITNESS="$WORK/w.txt" "$WORK/dl" "$WORK/evil_team.dylib")"
fi

if has lecture; then
  h1 "E bis. Apple read tools, fake secret on the heap"
  cat > "$WORK/gta2.plist" <<PL
<?xml version="1.0" encoding="UTF-8"?><!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict><key>com.apple.security.get-task-allow</key><true/></dict></plist>
PL
  for v in adhoc durci durci_gta; do clang -O0 -DROLE_heaptarget "$HERE/small.c" -o "$WORK/heap_$v"; done
  sign_adhoc "$WORK/heap_adhoc" app.shelltown.probe.heap
  sign_id "$WORK/heap_durci" app.shelltown.probe.heap -o runtime
  sign_id "$WORK/heap_durci_gta" app.shelltown.probe.heap -o runtime --entitlements "$WORK/gta2.plist"
  for v in adhoc durci durci_gta; do
    "$WORK/heap_$v" > /dev/null & pid=$!
    sleep 0.25
    for tool in stringdups leaks heap; do
      o=$(timeout 15 $tool $pid 2>&1); rc=$?
      say "  $v, $tool : code $rc, fake secret read: $(print -r -- "$o" | grep -c SHELLTOWN_FAUX_SECRET_TAS), $(print -r -- "$o" | grep -q 'not debuggable' && echo 'announces: process not debuggable' || echo 'full read')"
    done
    kill $pid 2>/dev/null; wait $pid 2>/dev/null
  done
fi

if has tcc; then
  h1 "F. TCC permissions: inheritance, disclaiming responsibility, identity spoofing"
  swiftc -O -swift-version 5 "$HERE/tccprobe.swift" -o "$WORK/tccprobe" -framework AppKit -framework IOKit 2>/dev/null || { say "tccprobe not built"; }
  build_small disclaim disclaim
  mkapp() { # folder identifier
    local app="$WORK/$1.app"; mkdir -p "$app/Contents/MacOS"; cp "$WORK/tccprobe" "$app/Contents/MacOS/tccprobe"
    cat > "$app/Contents/Info.plist" <<PL
<?xml version="1.0" encoding="UTF-8"?><!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict><key>CFBundleIdentifier</key><string>$2</string><key>CFBundleExecutable</key><string>tccprobe</string><key>CFBundlePackageType</key><string>APPL</string><key>LSUIElement</key><true/></dict></plist>
PL
  }
  mkapp usurpe app.shelltown.mac; codesign -f -s "$SIGN" --timestamp=none -o runtime "$WORK/usurpe.app" 2>/dev/null
  mkapp usurpe_adhoc app.shelltown.mac; codesign -f -s - "$WORK/usurpe_adhoc.app" 2>/dev/null
  mkapp autre_id app.shelltown.probe.autre; codesign -f -s "$SIGN" --timestamp=none -o runtime "$WORK/autre_id.app" 2>/dev/null
  say "--- bare binary, inherited from the session (no disclaim)"
  "$WORK/disclaim" 0 "$WORK/tccprobe"
  say "--- bare binary, with disclaimed responsibility"
  "$WORK/disclaim" 1 "$WORK/tccprobe"
  say "--- different code, same identifier app.shelltown.mac, signed with the same identity, with disclaim"
  "$WORK/disclaim" 1 "$WORK/usurpe.app/Contents/MacOS/tccprobe" --trousseau
  say "--- different code, same identifier, ad hoc, with disclaim"
  "$WORK/disclaim" 1 "$WORK/usurpe_adhoc.app/Contents/MacOS/tccprobe" --trousseau
  say "--- same identity, other identifier, with disclaim"
  "$WORK/disclaim" 1 "$WORK/autre_id.app/Contents/MacOS/tccprobe" --trousseau
fi

if has falsif; then
  h1 "G. Modify an already-running signed bundle"
  build_small tamper target
  app="$WORK/Tamper.app"; mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
  cp "$WORK/tamper" "$app/Contents/MacOS/Tamper"; echo original > "$app/Contents/Resources/web.js"
  cat > "$app/Contents/Info.plist" <<PL
<?xml version="1.0" encoding="UTF-8"?><!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict><key>CFBundleIdentifier</key><string>app.shelltown.probe.tamper</string><key>CFBundleExecutable</key><string>Tamper</string><key>CFBundlePackageType</key><string>APPL</string><key>LSUIElement</key><true/></dict></plist>
PL
  codesign -f -s "$SIGN" --timestamp=none -o runtime "$app" 2>/dev/null
  timeout 12 open -g -n "$app"; sleep 1
  say "signature before: $(codesign -v "$app" 2>&1 | head -1 | sed "s#$WORK/##" | grep . || echo valid)"
  say "writing a resource: $( { echo piege > "$app/Contents/Resources/web.js"; } 2>&1 && echo succeeded)"
  say "signature after: $(codesign -v "$app" 2>&1 | head -1 | sed "s#$WORK/##" | cut -c1-90)"
  sleep 4
  say "relaunch with the modified resource: $(timeout 8 "$app/Contents/MacOS/Tamper"; echo code $?)"
  say "binary replaced, re-signed with the same identity: $(cp "$WORK/target" "$app/Contents/MacOS/Tamper" && codesign -f -s "$SIGN" --timestamp=none -o runtime "$app" 2>&1 | grep -v replacing | head -1; codesign -v "$app" 2>&1 | head -1 | grep . || echo signature valid)"
  say "spctl : $(spctl -a -vv "$app" 2>&1 | head -1 | sed "s#$WORK/##")"
fi

if has calque; then
  h1 "H. Foreign window above the panel"
  swiftc -O -swift-version 5 "$HERE/overlay.swift" -o "$WORK/overlay" 2>/dev/null
  build_small disclaim disclaim
  say "--- with the permissions inherited from the session"
  timeout 10 "$WORK/overlay"
  say "--- without any TCC permission: is the overlay still seen?"
  timeout 10 "$WORK/disclaim" 1 "$WORK/overlay"
fi

if has web; then
  h1 "I. sandboxed iframe in WKWebView"
  swiftc -O -swift-version 5 "$HERE/webprobe.swift" -o "$WORK/webprobe" 2>&1 | grep -E "error" | head
  sign_id "$WORK/webprobe" app.shelltown.probe.web -o runtime
  # Local listener: whatever really gets through the CSP leaves a trace here.
  python3 -I "$HERE/listener.py" "$WORK/net.log" "$WORK/net.port" &
  net=$!
  sleep 0.3
  SONDE_NET="http://127.0.0.1:$(cat "$WORK/net.port")" timeout 15 "$WORK/webprobe" 2>/dev/null
  kill $net 2>/dev/null; wait $net 2>/dev/null
  say "--- requests received by the local listener"
  cat "$WORK/net.log" 2>/dev/null | sed 's/^/  /'
fi

say ""
say "WORK=$WORK"
