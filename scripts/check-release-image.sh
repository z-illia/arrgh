#!/usr/bin/env bash
set -euo pipefail

image=${1:?Specify the already built ARRgh image}
version=${2:?Specify the expected API version}
work=$(mktemp -d)
container=""
cleanup() {
  if [[ -n "$container" ]]; then docker rm -fv "$container" >/dev/null; fi
  rm -rf -- "$work"
}
trap cleanup EXIT

[[ "$(docker image inspect --format '{{.Os}}/{{.Architecture}}' "$image")" == linux/amd64 ]]
# The runtime can create its own token. The image must have no configured secrets.
docker image inspect "$image" > "$work/image.json"
python3 - "$work/image.json" <<'PY'
import json, re, sys
config = json.load(open(sys.argv[1], encoding="utf-8"))[0]["Config"]
for item in config.get("Env") or []:
    key, _, value = item.partition("=")
    if value and re.search("SECRET|PASSWORD|TOKEN|API_KEY|LICENSE_KEY", key, re.I):
        raise SystemExit(f"Unexpected configured secret in image environment: {key}")
PY

container=$(docker run --detach --publish 127.0.0.1::8080 "$image")
docker export "$container" | tar -tf - > "$work/files"
if grep -Ei '(^|/)(\.env(\.[^/]*)?|\.git|\.netrc|\.npmrc|id_(rsa|ed25519)|[^/]+\.(db|sqlite|key))(/|$)' "$work/files"; then
  echo "Unexpected private configuration, key or database in the image" >&2
  exit 1
fi
grep -Fx usr/share/licenses/arrgh/LICENSE "$work/files"

address=$(docker port "$container" 8080/tcp | head -1)
curl --retry 12 --retry-connrefused --retry-delay 1 --max-time 5 -fsS \
  "http://$address/api/version" > "$work/version.json"
curl --max-time 5 -fsS "http://$address/" > "$work/index.html"
python3 - "$work" "$version" <<'PY'
import json, pathlib, sys
work = pathlib.Path(sys.argv[1])
assert json.loads((work / "version.json").read_text())["current"] == sys.argv[2]
assert "/assets/" in (work / "index.html").read_text()
print(f"The linux/amd64 image serves ARRgh {sys.argv[2]} and the built WebUI")
PY
