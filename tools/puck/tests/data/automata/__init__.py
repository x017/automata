"""A tiny stand-in for the engine package, for Puck's tests."""

from ._core import Scene, Sprite
from .enums import Key

__all__ = ["Scene", "Sprite", "Key", "run_scene"]


def run_scene(path: str, max_frames: int = 0, headless: bool = False) -> int:
    """Plays a scene."""
    return 0
