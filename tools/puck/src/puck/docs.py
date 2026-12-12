"""The engine's documentation, for the assistant to search and read.

The docs are the engine's wiki (Markdown) and its ``llms.txt`` index. Puck
reads them from an engine checkout's ``docs/`` folder when it finds one
(``--docs``, ``$PUCK_DOCS``, or a ``docs/`` folder above the project), and
otherwise downloads the pages it is asked for from the engine's repository,
keeping them in a cache folder so each is fetched once.
"""

from __future__ import annotations

import os
import re
import urllib.error
import urllib.request
from dataclasses import dataclass
from pathlib import Path
from typing import Any

#: Where the docs live online (the same layout as a checkout's docs/ folder).
ONLINE = "https://raw.githubusercontent.com/x017/automata/main/docs/"

#: A wiki page name: folders and a .md file, nothing else.
_PAGE = re.compile(r"^[A-Za-z0-9_\-]+(/[A-Za-z0-9_\-]+)*\.md$")

#: An index line: `- [Title](https://…/docs/wiki/page.md): description`.
_ENTRY = re.compile(r"^- \[(?P<title>[^\]]+)\]\((?P<url>[^)]+)\)(?::\s*(?P<desc>.*))?$")


class DocsError(Exception):
    """A page that doesn't exist, or docs that can't be reached."""


@dataclass
class Page:
    """One entry of the index."""

    page: str
    title: str
    section: str
    summary: str


def find_local_docs(start: Path | None, explicit: str | None = None) -> Path | None:
    """An engine `docs/` folder (with `wiki/README.md`): `explicit`,
    `$PUCK_DOCS`, or the nearest above `start`."""
    for candidate in (explicit, os.environ.get("PUCK_DOCS")):
        if candidate:
            path = Path(candidate).expanduser()
            if (path / "wiki" / "README.md").exists():
                return path.resolve()
            if (path / "docs" / "wiki" / "README.md").exists():
                return (path / "docs").resolve()
            return None
    if start is not None:
        for folder in [start, *start.parents]:
            if (folder / "docs" / "wiki" / "README.md").exists():
                return (folder / "docs").resolve()
    return None


def default_cache() -> Path:
    """Where downloaded pages are kept."""
    base = os.environ.get("XDG_CACHE_HOME") or (Path.home() / ".cache")
    return Path(base) / "puck" / "docs"


class Docs:
    """The docs, from a local folder or online."""

    def __init__(self, local: Path | None, *, online: str | None = ONLINE, cache: Path | None = None) -> None:
        self.local = local
        self.online = online
        self.cache = cache or default_cache()
        self._index: list[Page] | None = None

    @property
    def source(self) -> str:
        """Where the docs come from, for project_info."""
        return str(self.local) if self.local else (self.online or "nowhere")

    # --- raw files -----------------------------------------------------------

    def _file(self, rel: str) -> str:
        """`rel` (like `site/llms.txt` or `wiki/guides/testing.md`) as text."""
        if self.local is not None:
            path = self.local / rel
            if not path.exists():
                raise DocsError(f"there's no {rel} in {self.local}")
            return path.read_text(encoding="utf-8")
        cached = self.cache / rel
        if cached.exists():
            return cached.read_text(encoding="utf-8")
        if not self.online:
            raise DocsError("no docs: start Puck with --docs pointing at an engine checkout's docs/ folder")
        try:
            with urllib.request.urlopen(self.online + rel, timeout=20) as response:  # noqa: S310 (fixed https base)
                text = response.read().decode("utf-8")
        except urllib.error.HTTPError as e:
            raise DocsError(f"{rel}: {e.code} {e.reason}" + (" (docs_search finds pages)" if e.code == 404 else "")) from e
        except (urllib.error.URLError, TimeoutError, OSError) as e:
            raise DocsError(f"can't download {self.online}{rel}: {e}") from e
        cached.parent.mkdir(parents=True, exist_ok=True)
        cached.write_text(text, encoding="utf-8")
        return text

    # --- the index -----------------------------------------------------------

    def index_text(self) -> str:
        """`llms.txt`: what the engine is, and every page with a summary."""
        return self._file("site/llms.txt")

    def index(self) -> list[Page]:
        """Every page in the index."""
        if self._index is None:
            pages, section = [], ""
            for line in self.index_text().splitlines():
                if line.startswith("## "):
                    section = line[3:].strip()
                elif m := _ENTRY.match(line.strip()):
                    url = m.group("url")
                    if "/docs/wiki/" in url:
                        pages.append(Page(url.split("/docs/wiki/", 1)[1], m.group("title"), section, m.group("desc") or ""))
            self._index = pages
        return self._index

    # --- pages ---------------------------------------------------------------

    def read(self, page: str) -> str:
        """One wiki page's Markdown (`page` like `guides/testing.md`)."""
        page = page.strip().lstrip("/").removeprefix("docs/").removeprefix("wiki/")
        if not page.endswith(".md"):
            page += ".md"
        if not _PAGE.match(page):
            raise DocsError(f"{page!r} isn't a page name (like guides/testing.md); docs_search finds pages")
        return self._file("wiki/" + page)

    def search(self, query: str, limit: int = 8) -> dict[str, Any]:
        """Pages whose title, summary or (when local or cached) text match `query`'s words."""
        words = [w for w in re.findall(r"[a-z0-9_]+", query.lower()) if len(w) > 1]
        if not words:
            raise DocsError("search for some words, like 'tilemap collision'")
        scored = []
        for p in self.index():
            head = f"{p.title} {p.summary} {p.page}".lower()
            score = sum(3 * head.count(w) for w in words)
            text = self._text_if_handy(p.page)
            snippet = ""
            if text is not None:
                low = text.lower()
                score += sum(min(low.count(w), 10) for w in words)
                if all(w in low for w in words):
                    score += 5
                snippet = _snippet(text, words)
            if score:
                scored.append((score, p, snippet))
        scored.sort(key=lambda s: -s[0])
        return {
            "query": query,
            "results": [
                {"page": p.page, "title": p.title, "section": p.section, "summary": p.summary, **({"snippet": s} if s else {})}
                for _, p, s in scored[:limit]
            ],
            "hint": "docs_read(page) gives a page in full.",
        }

    def _text_if_handy(self, page: str) -> str | None:
        """A page's text without downloading (local docs, or already cached)."""
        path = (self.local / "wiki" / page) if self.local else (self.cache / "wiki" / page)
        try:
            return path.read_text(encoding="utf-8")
        except OSError:
            return None


def _snippet(text: str, words: list[str], width: int = 240) -> str:
    """The lines around the first place most of `words` appear together."""
    lines = text.splitlines()
    best, best_score = 0, -1
    for i, line in enumerate(lines):
        window = " ".join(lines[i : i + 3]).lower()
        score = sum(w in window for w in words)
        if score > best_score:
            best, best_score = i, score
    return " ".join(" ".join(lines[best : best + 3]).split())[:width]
