"""Apsis pre-reviews GitHub pull requests."""

import os


__version__ = "0.0.12"


def apsis_env(name: str) -> str | None:
    """Read an Apsis setting, accepting the previous prefix for existing installations."""
    return os.environ.get(f"APSIS_{name}") or os.environ.get(f"PRBOT_{name}")
