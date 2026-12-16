"""Tests for Gem Dash. Run them with `oberon test`."""

import os

from automata.headless import run_report

LEVEL = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "level.ron")


def test_walking_into_a_gem_collects_it():
    # Hold W for a second: the player walks forward, into Gem 1.
    report = run_report(LEVEL, frames=90, input=[{"frame": 1, "hold": "w", "frames": 60}])
    assert report["ok"], report["error"]
    gems = {name: e["attributes"]["collected"] for name, e in report["entities"].items()
            if name.startswith("Gem")}
    assert gems == {"Gem 1": True, "Gem 2": False, "Gem 3": False, "Gem 4": False, "Gem 5": False}


def test_the_clock_runs_out():
    report = run_report(LEVEL, frames=31 * 60)
    game = report["entities"]["Game"]["attributes"]
    assert game == {"time_left": 0.0, "result": "Out of time!"}
