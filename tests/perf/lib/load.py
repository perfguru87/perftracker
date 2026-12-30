"""What all tests of the suite have in common. The kinds of tests and the names of their results are in perftrackerlib, see
`perftrackerlib.load.kinds`."""

from perftrackerlib.load.kinds import ptFiller, ptProbe
from perftrackerlib.rules import ptScaling


def scaling(suite) -> ptScaling:
    """What more workers must give. It follows the CPUs of the profile: the slower one of the server and the database decides."""
    limits = suite.profile.containers
    # Without a limit it is the whole Docker host, and we ask for no more than from the default profile
    cpus = min(limits[role].cpus or 4 for role in ("server", "database"))
    if cpus <= 1:
        # 10% less is the difference between equal runs: with exactly 1.0 the answer would be a chance
        return ptScaling(until=1, efficiency=0.9, because="with one CPU many workers together do not get more than one, but they "
                                                          "must not get much less")
    return ptScaling(until=cpus, efficiency=0.5, because=f"with {cpus:g} CPUs so many workers must get at least a half of what "
                                                         "they would get without disturbing each other")


class Filler(ptFiller):
    def __init__(self, suite):
        self.suite = suite


class Probe(ptProbe):
    def __init__(self, suite):
        self.suite = suite
