"""Loaded by `sour doctor` to find out whether mitmdump can run sour_policy.py.

mitmdump exits with status 1 when a script cannot be imported, and shuts down at once when it can.
The imports are the same as sour_policy.py's; addon/tests/test_probe.py keeps them in step.
"""

import asyncio
import collections
import functools
import hashlib
import inspect
import ipaddress
import json
import os
import re
import sqlite3
import sys
from datetime import datetime, timezone

from mitmproxy import ctx, http


def running():
    ctx.master.shutdown()
