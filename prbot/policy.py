"""Deterministic, local-first organization policy profile resolution."""
from __future__ import annotations
from typing import Any
import yaml
from .config import deep_merge, parse_config_dict

PROFILE_VERSION = 1

def _mapping(value: Any, label: str) -> dict[str, Any]:
    if value is None:
        return {}
    if not isinstance(value, dict):
        raise ValueError(f"{label} must be a mapping")
    return value

def load_profile(text: str | None, label: str) -> dict[str, Any]:
    if not text or not text.strip():
        return {"settings": {}, "constraints": {"required": {}, "forbidden_overrides": []}}
    try:
        data = yaml.safe_load(text)
    except yaml.YAMLError as exc:
        raise ValueError(f"invalid YAML in {label}") from exc
    data = _mapping(data, label)
    version = data.get("version", PROFILE_VERSION)
    if version != PROFILE_VERSION:
        raise ValueError(f"unsupported {label} version: {version!r}")
    settings = _mapping(data.get("settings"), f"{label}.settings")
    constraints = _mapping(data.get("constraints"), f"{label}.constraints")
    required = _mapping(constraints.get("required"), f"{label}.constraints.required")
    forbidden = constraints.get("forbidden_overrides", [])
    if not isinstance(forbidden, list) or any(not isinstance(p, str) or not p.strip() for p in forbidden):
        raise ValueError(f"{label}.constraints.forbidden_overrides must be a list of dotted paths")
    return {"settings": settings, "constraints": {"required": required, "forbidden_overrides": forbidden}}

def _flatten(value: dict[str, Any], prefix: str = "") -> dict[str, Any]:
    out: dict[str, Any] = {}
    for key, child in value.items():
        path = f"{prefix}.{key}" if prefix else str(key)
        if isinstance(child, dict) and child:
            out.update(_flatten(child, path))
        else:
            out[path] = child
    return out

def _has_path(value: dict[str, Any], path: str) -> bool:
    current: Any = value
    for part in path.split("."):
        if not isinstance(current, dict) or part not in current:
            return False
        current = current[part]
    return True

def resolve_profiles(organization: str, team: str | None = None, repository: str | None = None) -> dict[str, Any]:
    """Resolve org -> team -> repository settings and enforce trusted constraints."""
    profiles = [
        ("organization", load_profile(organization, "organization profile")),
        ("team", load_profile(team, "team profile")),
        ("repository", load_profile(repository, "repository profile")),
    ]
    effective: dict[str, Any] = {}
    sources: dict[str, str] = {}
    constraints = []
    for label, profile in profiles:
        effective = deep_merge(effective, profile["settings"])
        for path in _flatten(profile["settings"]):
            sources[path] = label
        if label != "repository":
            constraints.append((label, profile["constraints"]))
    repo_settings = profiles[2][1]["settings"]
    for label, constraint in reversed(constraints):
        for path in constraint["forbidden_overrides"]:
            if _has_path(repo_settings, path):
                raise ValueError(f"repository profile may not override protected setting: {path}")
        effective = deep_merge(effective, constraint["required"])
        for path in _flatten(constraint["required"]):
            sources[path] = f"{label} requirement"
    validated = parse_config_dict(effective)
    return {"version": PROFILE_VERSION, "effective": dict(validated), "sources": sources, "constraints_applied": True}
