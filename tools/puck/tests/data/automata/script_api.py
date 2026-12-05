"""The behaviour-script API (test copy)."""


class Input:
    """Keys and buttons."""

    def axis(self, negative: str, positive: str) -> float:
        """-1, 0 or 1 from two keys."""
        return 0.0


class Context:
    """The ``ctx`` every script function receives."""

    def __init__(self, host):
        self._host = host
        #: Keys, buttons and the mouse.
        self.input = Input()

    def log(self, *parts: object) -> None:
        """Writes to the Console."""


class Entity:
    """A scene entity as seen by a script."""

    def __init__(self, host, entity_id):
        self.id = entity_id
        self.name = ""

    def _private(self):
        pass
