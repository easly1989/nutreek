#!/usr/bin/env bash
# Registers a fictional account on an empty Nutreek and signs in with it.
# Usage: smoke.sh [base URL]. The server is the caller's to start and stop.
# The password is made here and never printed: no `set -x`, no `curl -v`.
set -euo pipefail
# Git Bash on Windows would rewrite a token starting with "/" into a Windows path.
export MSYS2_ARG_CONV_EXCL='csrf_token='

base=${1:-http://localhost:8080}
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

fail() {
  echo "smoke: $*" >&2
  exit 1
}

for i in $(seq 60); do
  curl -fsS -o /dev/null --max-time 2 "$base/healthz" 2>/dev/null && break
  [ "$i" = 60 ] && fail "/healthz did not answer"
  sleep 1
done

# The CSRF token of the form at $1, read with the cookie jar $2. html/template writes
# some characters of the base64 token as entities.
csrf() {
  curl -fsS -b "$2" -c "$2" "$base$1" >"$tmp/page"
  local token
  token=$(sed -n 's/.*name="csrf_token" value="\([^"]*\)".*/\1/p' "$tmp/page" | head -n 1)
  token=${token//&#43;/+}
  token=${token//&#61;/=}
  [ -n "$token" ] || fail "no CSRF token in $1"
  printf '%s' "$token"
}

# expect <step> <"status redirect"> <curl arguments...>
expect() {
  local step=$1 want=$2 got
  shift 2
  got=$(curl -sS -o /dev/null -w '%{http_code} %{redirect_url}' "$@")
  [ "$got" = "$want" ] || fail "$step: got '$got', want '$want'"
  echo "smoke: $step ok"
}

# The password reaches curl on stdin, so it is in no file and no process list.
password=$(openssl rand -hex 24)
email=smoke@example.test

# The POSTs carry Origin, as a browser's do: without it (or a Referer) the CSRF check
# refuses the form.
token=$(csrf /register "$tmp/reg")
printf '%s' "$password" | expect register "303 $base/onboarding" -b "$tmp/reg" -c "$tmp/reg" \
  --data-urlencode "csrf_token=$token" --data-urlencode "display_name=Smoke Test" \
  --data-urlencode "email=$email" --data-urlencode "password@-" -H "Origin: $base" "$base/register"

# A second cookie jar: nothing is left of the session the registration opened.
token=$(csrf /login "$tmp/login")
printf '%s' "$password" | expect login "303 $base/" -b "$tmp/login" -c "$tmp/login" \
  --data-urlencode "csrf_token=$token" --data-urlencode "email=$email" \
  --data-urlencode "password@-" -H "Origin: $base" "$base/login"

expect "signed-in page" "200 " -b "$tmp/login" "$base/settings"
expect "signed-out page" "303 $base/login" "$base/settings"
