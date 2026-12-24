from __future__ import annotations

import flatbuffers
import numpy as np

import typing
from enum import IntEnum
from typing import cast

uoffset: typing.TypeAlias = flatbuffers.number_types.UOffsetTFlags.py_type

class class_kind(IntEnum):
  None_ = cast(int, ...)
  from_ = cast(int, ...)
  zero = cast(int, ...)
  print = cast(int, ...)
  True_ = cast(int, ...)
  camelCase = cast(int, ...)
  snake_case_2 = cast(int, ...)

