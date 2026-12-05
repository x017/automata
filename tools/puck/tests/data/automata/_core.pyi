class Scene:
    """A scene: entities to save or play."""

    def add(self, entity: object) -> None:
        """Adds an entity."""
    @staticmethod
    def load(path: str) -> Scene:
        """Loads a scene file."""

class Sprite:
    """A 2D picture."""

    @property
    def size(self) -> tuple[float, float]:
        """Width and height."""
    @size.setter
    def size(self, value: tuple[float, float]) -> None: ...
