"""Native capture scenario for `items-import-state` (`import_state_test.cpp`)."""

GFX = True
SEED = "317"

STAGES = ("kept", "disassembled")


def verify(stage):
    assert stage.report is not None, f"{stage.name}: missing CRT import report"
