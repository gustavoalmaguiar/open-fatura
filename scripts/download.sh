# shellcheck shell=bash
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# For the scripts that download something from a site that isn't ours: source it, and call `download`.
# If the site doesn't answer, it keeps asking for 5 minutes, counted from the start of the script and
# not for each file, so that it ends before the job does (.github/workflows/motor.yml).

PATIENCE="${DOWNLOAD_PATIENCE:-300}"

# Usage: download <whose site it is> <address> <file> <seconds for each attempt>
download() {
  local whose="$1" url="$2" file="$3" longest="$4" wait=5 left code status after problem
  while true; do
    code=0
    status="$(curl -sSf --connect-timeout 10 --max-time "$longest" \
      -w '%{http_code} %header{retry-after}' -o "$file" "$url")" || code=$?
    # For how long the site says to wait, if it does. A date also counts there, but not here.
    after="${status#* }" status="${status%% *}"
    [[ "$after" =~ ^[0-9]{1,6}$ ]] || after=0
    [ "$code:$status" != 0:200 ] || return 0
    rm -f "$file"
    case "$code:$status" in
      # What curl says when there is no name, no connection, or it ends too soon.
      5:* | 6:* | 7:* | 16:* | 18:* | 28:* | 35:* | 52:* | 55:* | 56:* | 92:*) problem="didn't answer" ;;
      # None of our addresses redirects, so it's a page that says that the site is closed, or something like it.
      0:3?? | 22:408 | 22:429 | 22:5??) problem="answered with $status" ;;
      *)
        # Asking again would give the same.
        complain "$url can't be downloaded (curl: $code, HTTP: $status). Check the address in ${0##*/}."
        return 1
        ;;
    esac
    left=$((PATIENCE - SECONDS))
    if [ "$left" -le 0 ]; then
      complain "The site of $whose $problem for $((SECONDS / 60)) minutes. This isn't a problem of the code: run the failed jobs again later. Address: $url"
      return 1
    fi
    if [ "$after" -gt "$left" ]; then
      complain "The site of $whose $problem, and asks to wait for $after seconds. This isn't a problem of the code: run the failed jobs again later. Address: $url"
      return 1
    fi
    [ "$wait" -le "$left" ] || wait="$left"
    [ "$wait" -ge "$after" ] || wait="$after"
    echo "The site of $whose $problem. Asking again in $wait seconds." >&2
    sleep "$wait"
    wait=$((wait * 2))
    [ "$wait" -le 60 ] || wait=60
  done
}

# GitHub shows it at the top of the run, and not only in the middle of the log.
complain() {
  if [ "${GITHUB_ACTIONS:-}" = true ]; then echo "::error title=Download failed::$1"; else echo "$1" >&2; fi
}
