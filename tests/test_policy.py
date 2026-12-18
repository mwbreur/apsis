import pytest
from prbot.policy import resolve_profiles

def test_profiles_merge_org_team_repository_order():
    result = resolve_profiles(
        "version: 1\nsettings:\n  checks:\n    size:\n      max_files: 80\n",
        "version: 1\nsettings:\n  checks:\n    size:\n      max_lines: 500\n",
        "version: 1\nsettings:\n  checks:\n    size:\n      max_files: 20\n",
    )
    assert result["effective"]["checks"]["size"]["max_files"] == 20
    assert result["effective"]["checks"]["size"]["max_lines"] == 500
    assert result["sources"]["checks.size.max_files"] == "repository"
    assert result["sources"]["checks.size.max_lines"] == "team"

def test_required_constraints_cannot_be_weakened():
    result = resolve_profiles(
        "version: 1\nconstraints:\n  required:\n    checks:\n      lint:\n        enabled: true\n        severity: blocking\n",
        repository="version: 1\nsettings:\n  checks:\n    lint:\n      enabled: false\n      severity: advisory\n",
    )
    assert result["effective"]["checks"]["lint"]["enabled"] is True
    assert result["effective"]["checks"]["lint"]["severity"] == "blocking"

def test_forbidden_repository_override_is_rejected():
    with pytest.raises(ValueError, match="may not override"):
        resolve_profiles(
            "version: 1\nconstraints:\n  forbidden_overrides:\n    - checks.ci.required\n",
            repository="version: 1\nsettings:\n  checks:\n    ci:\n      required: []\n",
        )


def test_organization_requirements_outrank_team_requirements():
    result = resolve_profiles(
        "version: 1\\nconstraints:\\n  required:\\n    checks:\\n      lint:\\n        severity: blocking\\n",
        "version: 1\\nconstraints:\\n  required:\\n    checks:\\n      lint:\\n        severity: advisory\\n",
        "version: 1\\nsettings: {}\\n",
    )
    assert result["effective"]["checks"]["lint"]["severity"] == "blocking"

def test_invalid_profile_version_is_rejected():
    with pytest.raises(ValueError, match="unsupported"):
        resolve_profiles("version: 2\nsettings: {}\n")

def test_required_constraints_use_existing_apsis_validation():
    with pytest.raises(ValueError, match="cannot include"):
        resolve_profiles(
            "version: 1\nconstraints:\n  required:\n    checks:\n      ci:\n        required: [pre-review]\n"
        )
