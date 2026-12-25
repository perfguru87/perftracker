"""The test runner of 'make test-server'"""

import logging
import sys

from django.test.runner import DiscoverRunner


class _CurrentStderr:
    """A log handler keeps the sys.stderr of its creation, but --buffer replaces sys.stderr for each test"""
    @staticmethod
    def write(text):
        return sys.stderr.write(text)

    @staticmethod
    def flush():
        sys.stderr.flush()


class BufferedLogsRunner(DiscoverRunner):
    """
    With --buffer it also holds the logs of the server, and shows them only for the tests that fail.

    Many tests send wrong requests on purpose. The errors that the server logs for them look like failures of the tests,
    and hide the real ones
    """
    def setup_test_environment(self, **kwargs):
        super().setup_test_environment(**kwargs)
        loggers = [logging.getLogger()] + [x for x in logging.Logger.manager.loggerDict.values() if isinstance(x, logging.Logger)]
        for handler in {handler for logger in loggers for handler in logger.handlers}:
            if isinstance(handler, logging.StreamHandler) and handler.stream is sys.stderr:
                handler.setStream(_CurrentStderr())
