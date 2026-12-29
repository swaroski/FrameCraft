"""Client for FrameCraft. Uses the standard library only.

    from framecraft import FrameCraft
    with FrameCraft.local("films") as fc:
        film = fc.create_video(prompt="How tides work", script=open("script.txt").read())
        print(fc.render(film["project"])["path"])
"""
from __future__ import annotations

import json
import subprocess
import time
import urllib.error
import urllib.parse
import urllib.request
from typing import Any, Callable, Optional

from .actions import Actions

__all__ = ["FrameCraft", "FrameCraftError", "film", "scene", "layer"]


class FrameCraftError(Exception):
    pass


class FrameCraft(Actions):
    def __init__(self, url: str, token: str):
        self.url, self.token = url.rstrip("/"), token
        self._child: Optional[subprocess.Popen] = None

    @classmethod
    def local(cls, folder: str = ".", bin: str = "video", scripts: bool = False) -> "FrameCraft":
        """Starts a private server for a folder. Use it in a `with` block, or call `close`."""
        try:
            child = subprocess.Popen([bin, "serve", folder, "--listen", "127.0.0.1:0", *(["--allow-scripts"] if scripts else [])], stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True)
        except OSError as e:
            raise FrameCraftError(f'cannot start "{bin}": {e}') from e
        lines = [child.stdout.readline(), child.stdout.readline()]
        if not lines[1]:
            raise FrameCraftError(f'"{bin} serve" ended with code {child.wait()}')
        fc = cls(lines[0].split()[-1], lines[1].split()[-1])
        fc._child = child
        return fc

    def close(self) -> None:
        if self._child:
            self._child.terminate()
            self._child.wait()
            self._child.stdout.close()
            self._child = None

    def __enter__(self) -> "FrameCraft":
        return self

    def __exit__(self, *_: Any) -> None:
        self.close()

    def request(self, path: str, body: Any = None, method: Optional[str] = None) -> bytes:
        r = urllib.request.Request(self.url + path, method=method, data=None if body is None else json.dumps(body).encode(), headers={"Authorization": f"Bearer {self.token}", "Content-Type": "application/json"})
        try:
            with urllib.request.urlopen(r) as f:
                return f.read()
        except urllib.error.HTTPError as e:
            text = e.read()
            try:
                raise FrameCraftError(json.loads(text)["error"]) from None
            except (ValueError, KeyError):
                raise FrameCraftError(f"the server answered {e.code}") from None

    def _call(self, name: str, job: bool, args: dict, on_progress: Optional[Callable[[dict], None]] = None) -> Any:
        r = json.loads(self.request(f"/api/run/{name}", {k: v for k, v in args.items() if v is not None}))
        if not job:
            return r
        seen = None
        while r["status"] in ("queued", "running"):
            time.sleep(0.2)
            r = json.loads(self.request(f"/api/jobs/{r['id']}"))
            if on_progress and (r["stage"], r["done"]) != seen:
                seen = (r["stage"], r["done"])
                on_progress(r)
        if r["status"] != "done":
            raise FrameCraftError(r["error"] or r["status"])
        return r["result"]

    def frame(self, project: str, time: float, width: int = 960) -> bytes:
        """One frame as a PNG."""
        return self.request("/api/frame?" + urllib.parse.urlencode({"project": project, "time": time, "width": width, "layers": "false"}))


def film(title: str, scenes: list, **fields: Any) -> dict:
    """A complete project for `write_project`."""
    return {"version": 2, "title": title, **fields, "scenes": scenes}


def scene(id: str, *layers: dict, **fields: Any) -> dict:
    return {"id": id, **fields, "layers": list(layers)}


def layer(type: str, id: str, **fields: Any) -> dict:
    """`enter` stands for the reserved word `in`."""
    if "enter" in fields:
        fields["in"] = fields.pop("enter")
    return {"id": id, "type": type, **fields}
