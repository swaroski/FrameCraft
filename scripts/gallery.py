#!/usr/bin/env python3
"""Draws the gallery: a short clip of every skill and film, and a still of every style.

    python3 scripts/gallery.py target/release/video            what is missing
    python3 scripts/gallery.py target/release/video neon-sign  these again
"""
import json, math, os, re, subprocess, sys, tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "docs/gallery"
VIDEO = Path(sys.argv[1]).resolve()
FFMPEG = os.environ.get("FFMPEG") or str(next(iter(Path.home().glob(".cache/framecraft/ffmpeg/ffmpeg")), "ffmpeg"))
WIDTH = 640
# The second of each film that shows it best.
POSTERS = {"01-city-journey": 18, "02-perfume-ad": 17, "03-umbrella-cartoon": 14, "04-black-holes": 4, "05-child-survival": 12, "06-title-sequence": 18,
           "07-exploded-speaker": 9, "08-dialogue": 10, "09-social-product": 5, "10-cable-documentary": 30, "11-circle-area": 14, "12-scifi-trailer": 16}


def run(*a, **k):
    r = subprocess.run([str(x) for x in a], capture_output=True, text=True, **k)
    if r.returncode:
        raise RuntimeError(f"{' '.join(map(str, a[:4]))}\n{r.stderr[-800:]}")
    return r.stdout


def clip(src, dst, still_at, start=0, length=None):
    """A small silent film and the picture shown before it plays."""
    cut = ["-ss", start] + (["-t", length] if length else [])
    size = f"scale={WIDTH}:-2:flags=lanczos"
    run(FFMPEG, "-v", "error", "-y", *cut, "-i", src, "-an", "-vf", f"{size},fps=24,format=yuv420p", "-c:v", "libx264", "-preset", "veryslow",
        "-crf", 29, "-movflags", "+faststart", "-map_metadata", -1, f"{dst}.mp4")
    run(FFMPEG, "-v", "error", "-y", "-ss", still_at, "-i", src, "-frames:v", 1, "-vf", size, "-c:v", "libwebp", "-quality", 80, f"{dst}.webp")


def skill(id):
    ex = json.loads((ROOT / f"library/skills/{id}/example.json").read_text())
    with tempfile.TemporaryDirectory() as t:
        p = Path(t) / "p"
        run(VIDEO, "init", p)
        run(VIDEO, "skills", "apply", id, p)
        f = p / "project.json"
        d = json.loads(f.read_text())
        # The skill's own style and frame, as `video skills test` does it.
        d.update({k: v for k, v in ex.get("project", {}).items() if k in ("style", "output", "brand", "captions", "language")})
        f.write_text(json.dumps(d))
        w = d.get("output", {}).get("width", 1920)
        r = json.loads(run(VIDEO, "render", p, "--scale", 640 / w, "--fps", 24, "--crf", 16, "--samples", 1, "--json", "-o", p / "out.mp4"))
        clip(p / "out.mp4", OUT / "skills" / id, r.get("duration", r["frames"] / 24) * 0.7)


def style(id):
    """The same small scene in every style, so only the style changes."""
    def shape(i, kind, x, y, w, h, fill, **k):
        return {"id": i, "type": "shape", "shape": kind, "x": x, "y": y, "width": w, "height": h, "fill": fill, "role": "decor", **k}
    layers = [
        shape("sun", "ellipse", 1390, 430, 430, 430, "accent"),
        shape("far", "ellipse", 1500, 1130, 1900, 800, "series3"),
        shape("mid", "ellipse", 760, 1240, 2300, 780, "series2"),
        shape("near", "ellipse", 1700, 1330, 2100, 720, "surface"),
        {"id": "name", "type": "text", "text": id.replace("-", " ").capitalize(), "font": "display", "size": 150, "weight": 700, "x": 110, "y": 330,
         "anchor": [0, 0.5], "align": "left", "width": 1000},
        {"id": "note", "type": "text", "text": "A film about the hills", "font": "body", "size": 46, "color": "muted", "x": 116, "y": 110, "anchor": [0, 0.5], "align": "left"},
    ]
    with tempfile.TemporaryDirectory() as t:
        (Path(t) / "project.json").write_text(json.dumps({"version": 2, "title": id, "style": id, "output": {"width": 1920, "height": 1080, "fps": 24},
                                                          "scenes": [{"id": "a", "duration": 2, "layers": layers}]}))
        run(VIDEO, "inspect", t, "--time", 1, "--width", 1280, "-o", f"{t}/f.png")
        run(FFMPEG, "-v", "error", "-y", "-i", f"{t}/f.png", "-vf", f"scale={WIDTH}:-2:flags=lanczos", "-c:v", "libwebp", "-quality", 80, OUT / "styles" / f"{id}.webp")


def hero(_):
    """The README's opening: one scene, with the style changing on each beat."""
    names = ["candy", "blueprint", "swiss", "grand-foyer", "arcade", "terracotta", "neon", "chalk", "arctic", "leaded-window", "acid", "editorial"]
    fonts = json.loads((ROOT / "library/styles.json").read_text())
    sizes = {"Press Start 2P": 60, "Archivo Black": 100, "Orbitron": 84, "Syne": 88, "JetBrains Mono": 100, "Bebas Neue": 170, "Caveat": 160, "Cormorant Garamond": 140}
    beat, w, h = 0.75, 1280, 520
    total = beat * len(names)

    def shape(i, x, y, a, b, fill):
        return {"id": i, "type": "shape", "shape": "ellipse", "x": x, "y": y, "width": a, "height": b, "fill": fill, "role": "decor"}

    def sway(n, base, much, phase):
        return [[k * beat / 6, round(base + much * math.sin(2 * math.pi * ((n + k / 6) / len(names)) + phase), 2), "linear"] for k in range(7)]
    with tempfile.TemporaryDirectory() as t:
        for n, s in enumerate(names):
            layers = [
                shape("sun", sway(n, 960, 70, 0), sway(n, 250, 95, 1.6), 270, 270, "accent"),
                shape("far", sway(n, 1010, 40, 0.6), 640, 1300, 480, "series3"),
                shape("mid", sway(n, 480, 50, 2.4), 690, 1700, 460, "series2"),
                shape("near", sway(n, 1100, 30, 4), 740, 1600, 420, "surface"),
                {"id": "name", "type": "text", "text": "FrameCraft", "font": "display", "size": sizes.get(fonts[s]["fonts"]["display"], 118), "weight": 700, "x": 72, "y": 178, "anchor": [0, 0.5], "align": "left", "width": 640},
                {"id": "style", "type": "text", "text": "Style: " + s, "font": "body", "size": 26, "x": 76, "y": 66, "anchor": [0, 0.5], "align": "left"},
            ]
            p = Path(t) / f"{n:02}"
            p.mkdir()
            (p / "project.json").write_text(json.dumps({"version": 2, "title": s, "style": s, "output": {"width": w, "height": h, "fps": 24}, "scenes": [{"id": "a", "duration": beat, "layers": layers}]}))
            run(VIDEO, "render", p, "-f", "png", "-o", p / "f")
        files = sorted(Path(t).glob("*/f/**/*.png")) or sorted(Path(t).glob("**/*.png"))
        assert len(files) == round(total * 24), f"{len(files)} frames"
        for i, f in enumerate(files):
            f.rename(Path(t) / f"{i:04}.png")
        run(FFMPEG, "-v", "error", "-y", "-framerate", 24, "-i", f"{t}/%04d.png", "-c:v", "libwebp_anim", "-quality", 70, "-loop", 0, OUT / "hero.webp")


def rounded(w, h, gap=5, r=12):
    """An ffmpeg filter that rounds the corners and leaves a clear edge, because a README cannot set margins."""
    x, y = f"max(abs(X-{w / 2 - .5})-{w / 2 - gap - r}\\,0)", f"max(abs(Y-{h / 2 - .5})-{h / 2 - gap - r}\\,0)"
    return f"[a];color=black:s={w}x{h}:r=1:d=1,format=gray,geq=lum='255*clip({r}+0.5-hypot({x}\\,{y})\\,0\\,1)',loop=-1:1[m];[a][m]alphamerge=shortest=1"


def moving(id):
    """GitHub shows no video in a page, so the README gets moving pictures. They start where there is something to see."""
    src = OUT / "skills" / f"{id}.mp4"
    long = float(run(Path(FFMPEG).with_name("ffprobe"), "-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0", src))
    run(FFMPEG, "-v", "error", "-y", "-ss", long * 0.45, "-i", src, "-i", src, "-filter_complex",
        f"[0][1]concat=n=2:v=1,trim=0:{long},fps=12,scale=440:248:flags=lanczos,format=yuva420p{rounded(440, 248)}", "-c:v", "libwebp_anim", "-quality", 60, "-loop", 0, OUT / "readme" / f"{id}.webp")


def still(id):
    run(FFMPEG, "-v", "error", "-y", "-i", OUT / "films" / f"{id}.webp", "-filter_complex", f"scale=560:316:flags=lanczos:force_original_aspect_ratio=increase,crop=560:316,format=yuva420p{rounded(560, 316, 6, 14)}",
        "-frames:v", 1, "-c:v", "libwebp", "-quality", 80, OUT / "readme" / f"{id}.webp")


def wall(_):
    """96 styles in one picture, from dark to light."""
    s = json.loads((ROOT / "library/styles.json").read_text())
    def key(k):
        c = s[k]["colors"]["bg"]
        return sum(int(c[i:i + 2], 16) * w for i, w in ((1, 3), (3, 6), (5, 1)))
    ids = sorted(s, key=key)
    ids = [ids[round(i * (len(ids) - 1) / 95)] for i in range(96)]
    with tempfile.TemporaryDirectory() as t:
        for i, k in enumerate(ids):
            (Path(t) / f"{i:03}.webp").symlink_to(OUT / "styles" / f"{k}.webp")
        run(FFMPEG, "-v", "error", "-y", "-framerate", 1, "-i", f"{t}/%03d.webp", "-filter_complex", f"scale=160:90:flags=lanczos,tile=12x8,format=yuva420p{rounded(1920, 720, 0, 28)}",
            "-frames:v", 1, "-c:v", "libwebp", "-quality", 82, OUT / "readme/wall.webp")


def film(id):
    """The whole film, small, with its sound."""
    with tempfile.TemporaryDirectory() as t:
        w = json.loads((ROOT / "examples" / id / "project.json").read_text())["output"]["width"]
        x = ["--allow-scripts"] if id.startswith("10-") else []
        r = json.loads(run(VIDEO, "render", ROOT / "examples" / id, "--scale", WIDTH / w, "--fps", 24, "--crf", 16, "--json", *x, "-o", f"{t}/out.mp4"))
        run(FFMPEG, "-v", "error", "-y", "-i", f"{t}/out.mp4", "-c:v", "libx264", "-preset", "veryslow", "-crf", 29, "-pix_fmt", "yuv420p", "-c:a", "aac", "-b:a", "96k",
            "-movflags", "+faststart", "-map_metadata", -1, OUT / "films" / f"{id}.mp4")
        run(FFMPEG, "-v", "error", "-y", "-ss", POSTERS[id], "-i", f"{t}/out.mp4", "-frames:v", 1, "-c:v", "libwebp", "-quality", 80, OUT / "films" / f"{id}.webp")


def index():
    """What the page and docs/GALLERY.md show."""
    def head(p):
        return dict(re.findall(r"^(\w+): (.*)$", p.read_text().split("---")[1], re.M))
    films, skills = [], []
    for p in sorted(ROOT.glob("examples/*/project.json")):
        d = json.loads(p.read_text())
        films.append({"id": p.parent.name, "title": d["title"], "about": d.get("description", ""), "tall": d["output"]["height"] > d["output"]["width"]})
    for p in sorted(ROOT.glob("library/skills/*/SKILL.md")):
        m = head(p)
        skills.append({"id": p.parent.name, "title": m["name"], "about": m["description"], "category": m["category"]})
    styles = [{"id": k, "about": v["description"], "colors": v["colors"], "series": v["series"][:3], "fonts": v["fonts"]} for k, v in json.loads((ROOT / "library/styles.json").read_text()).items()]
    (OUT / "data.js").write_text("const DATA = " + json.dumps({"films": films, "skills": skills, "styles": styles}, ensure_ascii=False, separators=(",", ":")) + "\n")

    def grid(items, n):
        rows = [items[i:i + n] for i in range(0, len(items), n)]
        return "<table>\n" + "\n".join("<tr>" + "".join(f'<td width="{100 // n}%" valign="top">{x}</td>' for x in r) + "</tr>" for r in rows) + "\n</table>\n"
    e = lambda s: s.replace("&", "&amp;").replace("<", "&lt;").replace('"', "&quot;")
    md = ["# Gallery\n\nEvery picture here was drawn by FrameCraft from files in this repository. Open `docs/gallery/index.html` in a browser to see the shots move.\n",
          "## Example films\n", grid([f'<a href="../examples/{f["id"]}"><img src="gallery/films/{f["id"]}.webp" alt=""><br><b>{e(f["title"])}</b></a><br>{e(f["about"])}' for f in films], 3),
          "## Shots\n\nAdd one to your film with `video skills apply neon-sign my-film`.\n"]
    for c in sorted({s["category"] for s in skills}):
        md += [f"### {c.replace('-', ' ').capitalize()}\n", grid([f'<a href="../library/skills/{s["id"]}/SKILL.md"><img src="gallery/skills/{s["id"]}.webp" alt="{e(s["about"])}"></a><br><code>{s["id"]}</code>' for s in skills if s["category"] == c], 4)]
    md += ["## Styles\n\nThe same scene in each one. Start a film with `video init my-film --style chalk`.\n", grid([f'<img src="gallery/styles/{s["id"]}.webp" alt="{e(s["about"])}"><br><code>{s["id"]}</code>' for s in styles], 4)]
    (ROOT / "docs/GALLERY.md").write_text("\n".join(md))


if __name__ == "__main__":
    KINDS = {
        "films": (film, sorted(p.parent.name for p in ROOT.glob("examples/*/project.json")), "mp4"),
        ".": (hero, ["hero"], "webp"),
        "styles": (style, list(json.loads((ROOT / "library/styles.json").read_text())), "webp"),
        "skills": (skill, sorted(p.parent.name for p in ROOT.glob("library/skills/*/example.json")), "webp"),
    }
    used = re.findall(r"gallery/readme/([a-z0-9-]+)\.webp", (ROOT / "README.md").read_text())
    readme = lambda i: (wall if i == "wall" else still if i[0].isdigit() else moving)(i)
    KINDS["readme"] = (readme, [i for i in used if i not in ("studio", "tides")], "webp")
    want = sys.argv[2:]
    jobs = []
    for kind, (draw, ids, ext) in KINDS.items():
        (OUT / kind).mkdir(parents=True, exist_ok=True)
        jobs += [(draw, i) for i in ids if (i in want or kind in want if want else not (OUT / kind / f"{i}.{ext}").exists())]

    def one(job):
        try:
            job[0](job[1])
        except Exception as e:
            return f"{job[1]}: {e}"
    with ThreadPoolExecutor(3) as pool:
        # The README's pictures are cut from the skills' clips, so they come last.
        bad = [e for late in (False, True) for e in pool.map(one, [j for j in jobs if (j[0] is readme) == late]) if e]
    index()
    print("\n".join(bad) or f"{len(jobs)} drawn")
    sys.exit(bool(bad))
