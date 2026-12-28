"""Writes THIRD-PARTY.md from the packages the program is built from: python packaging/third-party.py"""
import collections, json, pathlib, subprocess

root = pathlib.Path(__file__).parent.parent
meta = json.loads(subprocess.run(["cargo", "metadata", "--format-version", "1", "--locked"], cwd=root, capture_output=True, check=True).stdout)
nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
packages = {p["id"]: p for p in meta["packages"]}
seen, todo = set(), [p["id"] for p in meta["packages"] if p["name"] == "scanner-map"]
while todo:
    i = todo.pop()
    if i in seen:
        continue
    seen.add(i)
    todo += [d["pkg"] for d in nodes[i]["deps"] if any(k["kind"] != "dev" for k in d["dep_kinds"])]
groups = collections.defaultdict(set)
for i in seen:
    p = packages[i]
    if p["source"]:
        groups[p["license"] or f"see {p['license_file']}"].add((p["name"], p["version"], p["repository"] or ""))

web = json.loads((root / "web/package-lock.json").read_text(encoding="utf8"))["packages"]
for path, p in web.items():
    if path and not p.get("dev"):
        name = path.split("node_modules/")[-1]
        groups[p.get("license", "unknown")].add((name, p["version"], f"https://www.npmjs.com/package/{name}"))

out = ["# Third-party software", "", "Scanner Map is under the MIT licence. It is built from the packages below, each under its own licence.", "",
       "**LAME** (through `mp3lame-encoder` and `mp3lame-sys`) makes the MP3 files and is under the GNU LGPL, version 3 or later here. It is compiled into the program.",
       "Scanner Map's complete source is available, so you can change LAME and build the program again with your version: see \"Building it yourself\" in the README.",
       "Its licence: <https://www.gnu.org/licenses/lgpl-3.0.html>. LAME: <https://lame.sourceforge.io>.", "",
       "**FDK AAC** (through `fdk-aac` and `fdk-aac-sys`) makes the M4A files. It is compiled into the program; its licence is at the end of this file.", "",
       "whisper.cpp and llama.cpp (MIT) and the speech and AI models are not part of the program. It downloads them when you choose them, under their own licences. The same goes for cloudflared (Apache-2.0), which runs a Cloudflare tunnel for whoever turns one on.", ""]
for licence in sorted(groups):
    out += [f"## {licence}", "", ", ".join(f"[{n}]({r}) {v}" if r else f"{n} {v}" for n, v, r in sorted(groups[licence])), ""]
fdk = next(pathlib.Path(p["manifest_path"]).parent for p in meta["packages"] if p["name"] == "fdk-aac-sys")
out += ["## FDK AAC Codec Library", "", "```text", (fdk / "aac/NOTICE").read_text(encoding="utf8").strip(), "```", ""]
(root / "THIRD-PARTY.md").write_bytes("\n".join(out).encode())
print(sum(map(len, groups.values())), "packages,", len(groups), "licences")
