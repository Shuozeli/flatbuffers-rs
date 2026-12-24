from __future__ import annotations

import flatbuffers
import numpy as np

import typing
from enum import IntEnum
from flatbuffers import table
from lambda_.Empty import Empty
from lambda_.Inner.Shared import Shared
from lambda_.Keyed import Keyed
from lambda_.python_table import python_table
from typing import cast

uoffset: typing.TypeAlias = flatbuffers.number_types.UOffsetTFlags.py_type

class Local(IntEnum):
  NONE = cast(int, ...)
  Empty = cast(int, ...)
  python_table = cast(int, ...)
  other = cast(int, ...)
  Keyed = cast(int, ...)
def LocalCreator(union_type: typing.Literal[Local.NONE, Local.Empty, Local.python_table, Local.other, Local.Keyed], table: table.Table) -> typing.Union[None, Empty, python_table, Shared, Keyed]: ...

