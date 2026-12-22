"""Offline local-link and heading-anchor checks for maintained Markdown.

Checks inline links and link definitions, not external URLs or Vero source semantics.
"""

import re
import unicodedata
from pathlib import Path
from urllib.parse import unquote, urlsplit

INLINE_CODE = re.compile(r"(?<!`)(`+)(?!`)[\s\S]*?\1(?!`)")
INLINE_LINK = re.compile(r'\]\(\s*(?:<([^>]+)>|([^\s)]+))(?:\s+"[^"]*")?\s*\)')
LINK_DEFINITION = re.compile(r"^ {0,3}\[(?!\^)[^\]]+\]:\s*<?([^\s>]+)", re.MULTILINE)


def without_fences(text):
    lines = []
    fence = None
    for line in text.splitlines():
        if fence:
            if re.fullmatch(rf" {{0,3}}{re.escape(fence[0])}{{{fence[1]},}}\s*", line):
                fence = None
        else:
            opening = re.match(r"^ {0,3}(`{3,}|~{3,})", line)
            if opening:
                marker = opening[1]
                fence = (marker[0], len(marker))
            else:
                lines.append(line)
    return "\n".join(lines)


def heading_anchors(text):
    text = without_fences(text)
    result = set()
    for heading in re.findall(r"^ {0,3}#{1,6}\s+(.+?)\s*#*\s*$", text, re.MULTILINE):
        heading = heading.lower().replace("`", "")
        base = "".join(
            c
            for c in heading
            if c in "_- " or not unicodedata.category(c).startswith(("P", "S", "C"))
        )
        base = base.replace(" ", "-")
        slug, n = base, 0
        while slug in result:
            n += 1
            slug = f"{base}-{n}"
        result.add(slug)
    prose = INLINE_CODE.sub("", text)
    result.update(re.findall(r"<a\s+(?:id|name)=[\"\']([^\"\']+)[\"\']", prose))
    return result


def link_targets(text):
    prose = INLINE_CODE.sub("", without_fences(text))
    for angle, bare in INLINE_LINK.findall(prose):
        yield angle or bare
    yield from LINK_DEFINITION.findall(prose)


def check_links(root, paths):
    root = root.resolve()
    errors, count, cache = [], 0, {}
    for path in paths:
        path = path.resolve()
        text = path.read_text(encoding="utf-8")
        for target in link_targets(text):
            url = urlsplit(target)
            if url.scheme or url.netloc:
                continue
            count += 1
            dest = (
                (path.parent / unquote(url.path)).resolve()
                if url.path
                else path.resolve()
            )
            prefix = f"{path.relative_to(root)}: {target}"
            if not dest.is_relative_to(root):
                errors.append(f"{prefix}: outside repository")
            elif not dest.exists():
                errors.append(f"{prefix}: missing target")
            elif url.fragment and dest.suffix.lower() == ".md":
                if dest not in cache:
                    cache[dest] = heading_anchors(dest.read_text(encoding="utf-8"))
                if unquote(url.fragment) not in cache[dest]:
                    errors.append(f"{prefix}: missing anchor")
    return errors, count


def maintained_paths(root):
    guides = (
        "AGENTS.md",
        "CONTRIBUTING.md",
        "README.md",
        "examples/README.md",
        "editors/README.md",
        "tests/README.md",
        "tests/specimens/README.md",
    )
    return sorted(
        {
            path
            for base in ("docs", ".agents")
            for path in (root / base).rglob("*.md")
        }
        | set(root.glob("examples/*/README.md"))
        | set(root.glob("editors/*/README.md"))
        | set(root.glob("tests/fixtures/*/README.md"))
        | set(root.glob("tests/specimens/*/README.md"))
        | {root / name for name in guides}
    )


def main():
    root = Path(__file__).resolve().parents[1]
    paths = maintained_paths(root)
    errors, count = check_links(root, paths)
    if errors:
        print("\n".join(errors))
        return 1
    print(f"PASS: {len(paths)} Markdown files, {count} local links/anchors")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
