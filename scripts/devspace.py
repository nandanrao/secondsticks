"""Shared by the dev-* scripts: where the test space is, and what goes in it (plan §6)."""

import gzip
import os
import re
import stat
import xml.etree.ElementTree as ET
from pathlib import Path

DEV = Path(os.environ.get("SECONDSTICKS_DEV", Path.home() / "secondsticks-dev"))
PRISTINE = DEV / "pristine"
RUN = DEV / "run"

EDITING = Path("/Volumes/BF Editing/BAD FEMINIST2_WORKING ELEMENTS")
FOOTAGE = Path("/Volumes/Bad Feminist 4")

PROJECTS = {1: "BAD FEMINIST.prproj", 2: "BAD FEMINIST 2 ROUND.prproj"}
PROJECT_DIR = EDITING / "03_PROJECTS/PRODUCCION NOV26/BAD FEMINIST PROD"
PROXY_DIRS = {
    1: EDITING / "01_MEDIA IN/01_VIDEO/03_Proxies premiere",
    2: EDITING / "01_MEDIA IN/01_VIDEO/04_Proxies premiere 2d Round",
}
SOUND_DIRS = {
    1: EDITING / "01_MEDIA IN/02_AUDIO/02_AUDIO",
    2: EDITING / "01_MEDIA IN/02_AUDIO/02_AUDIO_2NDROUND",
}

DAYS = [(1, 5), (1, 11), (2, 2), (2, 3), (2, 6), (2, 15), (2, 17), (2, 20), (2, 21), (2, 22)]

# (round, setup) the user says were done badly in Premiere. Never score against these.
BAD_IN_KEY = {(2, "70"), (2, "70A"), (2, "131")}


def day_folder(round_no: int, day: int) -> str:
    """Day numbers repeat between the rounds, so the folder names carry both."""
    return f"R{round_no} DAY {day}"


def read_project(path: Path) -> ET.Element:
    """Parse a Premiere project: gzipped XML."""
    xml = gzip.decompress(path.read_bytes())
    if b"<!DOCTYPE" in xml[:5000] or b"<!ENTITY" in xml:
        raise SystemExit(f"{path}: refusing to parse a project with a DTD")
    return ET.fromstring(xml)


def clip_stem(name: str) -> str:
    """`A028C001_260928JN_Proxy.mov` and `A028C001_260928JN.MP4` both give `a028c001_260928jn`."""
    return re.sub(r"_proxy$", "", os.path.splitext(os.path.basename(name))[0], flags=re.I).lower()


def day_in_path(path: str) -> int | None:
    found = re.search(r"/DAY ?(\d+)", path, re.I)
    return int(found[1]) if found else None


def original_days(project: ET.Element) -> dict[str, int]:
    """Clip stem to shoot day, from the original paths the project remembers."""
    days: dict[str, set[int]] = {}
    for media in project.iter("Media"):
        for tag in ("ActualMediaFilePath", "FilePath"):
            path = media.findtext(tag) or ""
            day = day_in_path(path)
            if day and re.search(r"\.(mp4|mov|mxf)$", path, re.I) and "roxies" not in path:
                days.setdefault(clip_stem(path), set()).add(day)
    clashes = {stem: found for stem, found in days.items() if len(found) > 1}
    if clashes:
        raise SystemExit(f"clips the project puts in two days: {clashes}")
    return {stem: found.pop() for stem, found in days.items()}


def set_writable(root: Path, writable: bool) -> None:
    """Lock or unlock a tree. Folders too, or files could still be replaced."""
    for folder, _, files in os.walk(root):
        for path in [Path(folder), *(Path(folder) / name for name in files)]:
            mode = path.stat().st_mode
            wanted = mode | stat.S_IWUSR if writable else mode & ~0o222
            if wanted != mode:
                path.chmod(wanted)
