#!/usr/bin/env bash
# Deploys the debug app after a commit on main: installs dependencies, builds the frontend and makes sure `pnpm tauri dev` is running,
# so the latest state is always on screen. Started by .githooks/post-commit.
#
#   scripts/deploy-debug.sh          called by the hook: checks the commit, then re-runs itself detached
#   scripts/deploy-debug.sh --run    does the deploy in the foreground (also usable by hand)
#
# Port 1430 is the Vite port of Show (Planets uses 1420, so both apps can run at once).
# Runs on Windows (Git Bash) and macOS (bash 3.2). Tests are off by default; DEPLOY_TESTS=1 runs `cargo test --workspace` first.
# Output goes to deploy-debug.log and tauri-dev.log in the repo root (both git-ignored).
set -u
# DEPLOY_DEBUG=0 switches the deploy off.
[ "${DEPLOY_DEBUG:-1}" = "0" ] && exit 0
# A git hook does not have the PATH of the login shell. On macOS, rustup from Homebrew is keg-only (its bin folder honours
# rust-toolchain.toml), pnpm lives in /opt/homebrew/bin and node may sit in ~/.local/bin. Folders that do not exist are harmless.
export PATH="/opt/homebrew/opt/rustup/bin:/opt/homebrew/bin:$HOME/.cargo/bin:$HOME/.local/bin:$PATH"

root=$(git rev-parse --show-toplevel)
# Optional: DEPLOY_INSTALL_WRAPPER names an executable that `pnpm install` is run through (for example to serialise installs across
# several checkouts); without it, or when it is not executable, the install runs directly. The default is a wrapper some machines have.
install="${DEPLOY_INSTALL_WRAPPER:-$HOME/.claude/bin/heavy-lock}"
[ -x "$install" ] || install=""
lock="$root/.git/deploy.lock"
log="$root/deploy-debug.log"

if [ "${1:-}" != "--run" ]; then
  # Only the main checkout on main: other worktrees and branches are work in progress, and the squash merge lands on main.
  [ "$(git rev-parse --git-dir)" = "$(git rev-parse --git-common-dir)" ] || exit 0
  [ "$(git symbolic-ref --short -q HEAD)" = "main" ] || exit 0
  nohup bash "$0" --run >>"$log" 2>&1 </dev/null &
  exit 0
fi

# A lock that survived a killed deploy (SIGKILL, reboot) would block every later deploy: one older than 30 minutes is stale.
[ -d "$lock" ] && [ -n "$(find "$lock" -maxdepth 0 -mmin +30 2>/dev/null)" ] && rmdir "$lock" 2>/dev/null

# One deploy at a time. A commit that arrives meanwhile sets a flag and the running deploy goes round once more.
if ! mkdir "$lock" 2>/dev/null; then
  touch "$lock.again"
  exit 0
fi
trap 'rmdir "$lock" 2>/dev/null' EXIT

cd "$root" || exit 1

# Stops the dev app of THIS checkout only: the `tauri dev` processes whose working directory is app/ (Planets runs the same command in
# its own folder) and the debug binary. Waits until port 1430 is free.
stop_show_dev() {
  for pid in $(pgrep -f "tauri dev|vite" 2>/dev/null); do
    cwd=$(lsof -a -p "$pid" -d cwd -Fn 2>/dev/null | sed -n 's/^n//p')
    [ "$cwd" = "$root/app" ] && kill "$pid" 2>/dev/null
  done
  pkill -f "$root/target/debug/show-app" 2>/dev/null
  i=0
  while curl -s -o /dev/null --max-time 1 http://localhost:1430 && [ $i -lt 20 ]; do sleep 0.5; i=$((i + 1)); done
}

while :; do
  rm -f "$lock.again"
  echo "=== $(date '+%Y-%m-%d %H:%M:%S') deploy $(git log -1 --format='%h %s')"

  if [ "${DEPLOY_TESTS:-0}" = 1 ] && ! cargo test --workspace; then
    echo "tests failed, app not deployed"
  elif ! (cd app && $install pnpm install --frozen-lockfile); then
    echo "pnpm install failed, app not deployed"
  elif ! (cd app && pnpm build); then
    echo "frontend build failed, app not deployed"
  else
    # `tauri dev` rebuilds only for changes inside app/src-tauri. Rust changes in crates/ (or Cargo files) need a restart of the
    # running dev app; frontend changes are picked up by Vite on their own.
    head=$(git rev-parse HEAD)
    last=$(cat "$root/.git/deploy-last" 2>/dev/null || echo "")
    rust_changed=1
    if [ -n "$last" ] && git cat-file -e "$last" 2>/dev/null; then
      git diff --name-only "$last" "$head" | grep -qE '^(crates/|app/src-tauri/|Cargo\.(toml|lock)$)' || rust_changed=0
    fi
    if curl -s -o /dev/null --max-time 2 http://localhost:1430 && [ "$rust_changed" = 1 ]; then
      echo "Rust changed: restarting pnpm tauri dev"
      stop_show_dev
    fi
    if curl -s -o /dev/null --max-time 2 http://localhost:1430; then
      echo "pnpm tauri dev is running and picks up the change"
    else
      echo "starting pnpm tauri dev"
      (cd app && nohup pnpm tauri dev >>"$root/tauri-dev.log" 2>&1 </dev/null &)
    fi
    echo "$head" > "$root/.git/deploy-last"
  fi

  [ -f "$lock.again" ] || break
done
