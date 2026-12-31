"""`maths("_matrix.h")`: a header of src/xrCore as maths.sh has it"""
import os
import subprocess

FOLDER = subprocess.run([os.path.join(os.path.dirname(os.path.abspath(__file__)), "maths.sh")], check=True, capture_output=True, text=True).stdout.strip()


def folder(src):
    """The same for a rig that may also be told an older src: that one has its own"""
    today = os.path.join(os.path.dirname(os.path.abspath(__file__)), "../../../../src")
    if not src or os.path.realpath(src) == os.path.realpath(today):
        return FOLDER
    with open(f"{src}/xrCore/_std_extensions.h", encoding="latin-1") as f:
        return f"{src}/xrCore" if "IC float _sqrt_sse" in f.read() else FOLDER  # from after they were taken out


def maths(name):
    with open(f"{FOLDER}/{name}", encoding="latin-1") as f:
        return f.read()
