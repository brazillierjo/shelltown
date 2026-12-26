# Functions shared by Shelltown's git hooks (sourced by pre-commit and pre-push). Not a hook itself.
# Hooks run at the repository root. Husky reads ~/.config/husky/init.sh before each hook: that is where the PATH of a graphical
# client goes (CONTRIBUTING.md, Git hooks).

# need <tool> <how to install it>: stops the hook, with a message, if the tool is missing. Never skips a check.
need() {
  command -v "$1" >/dev/null 2>&1 && return 0
  echo "hook: \"$1\" is not in the PATH seen by git, the check cannot run." >&2
  echo "       $2" >&2
  echo "       (From a graphical client, add the PATH in ~/.config/husky/init.sh. Human emergency: git ... --no-verify.)" >&2
  exit 1
}

# step <description> <command...>: announces what runs, runs it, and stops the hook if it fails.
step() {
  desc=$1; shift
  echo "hook > $desc"
  "$@" || { echo "hook: \"$desc\" failed. Fix it, do not work around it (no --no-verify for an agent)." >&2; exit 1; }
}

need_web() {
  need node "Install Node 24: brew install node@24"
  [ -d web/node_modules ] || { echo "hook: web/node_modules is missing. Run: cd web && npm ci" >&2; exit 1; }
}

need_rust() {
  need cargo 'Rust: export PATH="/opt/homebrew/opt/rustup/bin:$HOME/.cargo/bin:$PATH" (brew install rustup && rustup toolchain install stable)'
}

# touches <pattern>: true if one of the files listed in $FILES matches the pattern (extended regular expression).
touches() { printf '%s\n' "$FILES" | grep -Eq "$1"; }
