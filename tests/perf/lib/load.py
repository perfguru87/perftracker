"""What all tests of the suite have in common. The kinds of tests and the names of their results are in perftrackerlib, see
`perftrackerlib.load.kinds`."""

from perftrackerlib.load.kinds import ptFiller, ptProbe
from perftrackerlib.rules import ptScaling

# The server has one CPU in the default profile, so more workers can't give much more. But they must not disturb each other
SCALING = ptScaling(until=2, efficiency=0.5, because="the server has one CPU, so many workers together do not get more than "
                    "one, but they must not get less")


class Filler(ptFiller):
    def __init__(self, suite):
        self.suite = suite


class Probe(ptProbe):
    def __init__(self, suite):
        self.suite = suite
