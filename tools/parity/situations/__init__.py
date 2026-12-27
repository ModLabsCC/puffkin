"""Scenarios for what no list of vanilla's leads to, written by hand.

The report lists the methods that no scenario runs. Add a function to the file it fits that makes one
happen. Its name becomes the name of the scenario, and vanilla records what has to happen.
"""

from . import blocks, combat, commands, entities, menus, mobs, players, villages, worlds
from .common import SITUATIONS

__all__ = ["SITUATIONS"]
