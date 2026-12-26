#!/bin/sh
# Checks the final-build binary without running it on real data (`engine/verify-final.sh`).
#
# The final build reads `~/.claude` and has no option to divert it, so it is never really run. Its refusals can be
# checked at the very start (argument parsing), and the rest is read from the binary itself.
set -eu
cd "$(dirname "$0")"
export PATH="/opt/homebrew/opt/rustup/bin:$HOME/.cargo/bin:$PATH"
target="${CARGO_TARGET_DIR:-$PWD/target}"
# Cargo's own output is only worth reading when the build fails; a silent wait on another build's lock is said by the caller.
build_log="$(mktemp)"
if ! cargo build --release --locked -p shelltown-engine >"$build_log" 2>&1; then
    cat "$build_log"
    rm -f "$build_log"
    printf '%s\n' "FAIL   the final engine does not build"
    exit 1
fi
rm -f "$build_log"
bin="$target/release/shelltown-engine"
failed=0
say() { printf '%s\n' "$1"; }
ko() { say "FAIL   $1"; failed=1; }
ok() { say "ok     $1"; }

# 1. No test or development option: refused, exit code 2, before touching anything. The list is every option of
#    `shelltown-engine/src/args.rs` behind `test-tools` or `dev-ws`. Exit code 2 alone would also be a missing `--client-fd`:
#    the refusal must name the option ("unknown option").
for option in --data-dir --claude-home --claude-bin --home --claude-env --history-any-load --hosted-confirm-ms --seal-key-file --codex-bin --open-bin --gh-bin --count-only --no-agents-cli --no-history --no-local --test-blocking-open --test-signature-wait-ms --test-mcp-write-every-ms --heartbeat-ms --agents-every-ms --agents-timeout-ms --archive-after-ms --room-linger-ms --dev-ws --dev-ws-info --dev-ws-origin --demo; do
    if refusal="$("$bin" "$option" /nulle/part 2>&1 >/dev/null)"; then
        ko "$option accepted"
    else
        code=$?
        case "$refusal" in
            *"unknown option: $option"*) if [ "$code" = 2 ]; then ok "$option refused"; else ko "$option: exit code $code"; fi ;;
            *) ko "$option: not refused as an unknown option (exit code $code)" ;;
        esac
    fi
done

# 2. None of this in the binary.
strings_out="$(mktemp)"
trap 'rm -f "$strings_out"' EXIT
/usr/bin/strings -a "$bin" > "$strings_out"
# Sec-WebSocket-Accept: marks the server side. The Codex daemon client (codexdaemon.rs) writes Sec-WebSocket-Key: allowed.
for word in tungstenite --dev-ws --claude-home --data-dir --count-only --test-blocking-open --test-signature-wait-ms --test-mcp-write-every-ms dev-token-accepted Sec-WebSocket-Accept; do
    if grep -q -- "$word" "$strings_out"; then ko "\"$word\" present in the binary"; else ok "\"$word\" absent from the binary"; fi
done

# 3. No port possible. The engine now listens on a Unix socket (`hook.sock`, 0600, decisions module): `listen`,
#    `accept` and `bind` are therefore imported. What proves there is no port: no IP address, no resolver, no standard
#    library TCP or UDP socket in the binary, and a `bind` always preceded by `AF_UNIX` (read in the sources).
imports="$(/usr/bin/nm -u "$bin" 2>/dev/null || true)"
symbols="$(/usr/bin/nm "$bin" 2>/dev/null || true)"
for symbol in _getaddrinfo _gethostbyname _inet_pton _inet_addr; do
    if printf '%s\n' "$imports" | grep -qx "$symbol"; then ko "$symbol imported"; else ok "$symbol absent from the imports"; fi
done
for word in TcpListener UdpSocket TcpStream SocketAddrV4 SocketAddrV6; do
    if printf '%s\n' "$symbols" | grep -q "$word"; then ko "$word in the binary"; else ok "$word absent from the binary"; fi
done
inet_in_sources="$(grep -rn 'TcpListener\|UdpSocket\|AF_INET\|127\.0\.0\.1' shelltown-engine/src shelltown-core/src 2>/dev/null | grep -v '^shelltown-engine/src/ws.rs' | grep -v '^[^:]*:[0-9]*: *//' || true)"
if [ -z "$inet_in_sources" ]; then ok "no IP address or network socket in the sources outside ws.rs (dev-ws)"; else ko "network socket in the sources: $inet_in_sources"; fi

# 4. `claude` is never launched without a signature check.
if grep -q "com.anthropic.claude-code" "$strings_out"; then ok "claude signature requirement present"; else ko "signature requirement absent"; fi

# 5. The WebSocket dependency is not built without the feature.
if cargo tree --locked -p shelltown-engine -e normal 2>/dev/null | grep -q tungstenite; then ko "tungstenite in the final build tree"; else ok "tungstenite outside the final build tree"; fi

# 6. The MCP helper (`shelltown-mcp`) of the final build reads no path argument and has no test trace.
build_log="$(mktemp)"
if cargo build --release --locked -p shelltown-mcp >"$build_log" 2>&1; then
    mcp_strings="$(/usr/bin/strings -a "$target/release/shelltown-mcp")"
    for word in --socket test-tools; do
        if printf '%s\n' "$mcp_strings" | grep -q -- "$word"; then ko "\"$word\" present in shelltown-mcp"; else ok "\"$word\" absent from shelltown-mcp"; fi
    done
else
    cat "$build_log"
    ko "the final shelltown-mcp does not build"
fi
rm -f "$build_log"

if [ "$failed" = 0 ]; then say "=== final build compliant"; else say "=== final build NOT compliant"; exit 1; fi
