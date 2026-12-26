# Security probe

Real attacks and measurements, to check the security guarantees. This is not the product. The product's automated tests (`sec_*`) will take over these scenarios.

Everything is built and run in a `mktemp -d` folder. The signed binaries are emptied out at the end: no signed attack binary remains.

```
SHELLTOWN_SIGN_ID=<fingerprint> tools/sec-probe/run.sh [sections]
PROBE_WORK=$(mktemp -d) SHELLTOWN_SIGN_ID=<fingerprint> python3 tools/sec-probe/cc_security.py [trials]
```

Write the output to a file. The reference logs, redacted, are in `build/evidence/securite/` (not versioned).

| `run.sh` section | Question |
|---|---|
| `pair` | What are `LOCAL_PEERTOKEN` and `SecCodeCopyGuestWithAttributes` worth against a fake client and a fake engine? |
| `contrainte` | Do launch constraints work with an Apple Development signature? |
| `memoire` | `task_for_pid`, `lldb`, `vmmap`, `sample`, `ps`, `DYLD_INSERT_LIBRARIES`, library validation |
| `lecture` | `stringdups`, `leaks`, `heap` on a fake secret in the heap |
| `tcc` | Inherited TCC rights, giving up responsibility, impersonation by the same identity, keychain |
| `falsif` | Modifying an already launched signed bundle |
| `calque` | Is a foreign window above the panel visible? |
| `web` | What a `sandbox` iframe can do in WKWebView, with a witness without CSP |

| `cc_security.py` trial | Question, on the real `claude` with the simulated model of `tools/cc-probe` |
|---|---|
| `live`, `livei` | Does a live session see a change to `settings.json`? |
| `exec` | Who launches the hook? `exec` form, launch constraint on the Anthropic team |
| `sandbox` | What a command can do in Claude Code's sandbox |
| `deuxhooks` | Does a slow hook learn that another one has decided? |

## Precautions

- **System dialogs.** A debugger on a non-hardened target opens "Developer Tools Access". A keychain read without the right opens a password prompt, even with `kSecUseAuthenticationUIFail`. Both cases are disabled or avoided by default: `SONDE_DIALOGUES=1` re-enables the first. The second goes through `SecKeychainSetUserInteractionAllowed(false)`.
- **No TCC prompt.** Only state reads are done: `AXIsProcessTrusted`, `CGPreflight*`, `IOHIDCheckAccess`, `AEDeterminePermissionToAutomateTarget` without prompting. No Apple Event is sent.
- **Keychain.** The `tcc` section reads the `app.shelltown.mac.probe` test entry created by `tools/permission-probe`, whose value is known and not secret. It prints nothing and writes nothing.
- `HOME` and `CLAUDE_CONFIG_DIR` are dummies in `cc_security.py`: nothing real is read or written.
