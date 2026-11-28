"""Portable, editor-independent Natural Shaping project workflows."""

from .errors import WorkflowError
from .project import Project

__all__ = ["Project", "WorkflowError"]
__version__ = "0.12.0"
