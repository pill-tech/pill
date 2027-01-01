#!/bin/sh
# PillBench's sandbox provider, as a world's hub knows it: this path is kept
# in the hub's record, so it stays the same when a golden snapshot is
# restored into a world with another folder. The hub starts a provider's
# program with PATH, HOME, TMPDIR and LANG alone, and TMPDIR is the world's
# own (kit/world.mjs), so it finds the program that world set up
# (kit/sandbox.mjs).
exec "${TMPDIR:?no TMPDIR: only a bench world runs this}/bench-sandbox" "$@"
