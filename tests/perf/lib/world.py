"""What the database has at each volume: who owns a job, and what is in it.

Nothing here is random. Everything follows from the number of a job, so that two runs have the same data, and a run can
continue with the database of an earlier one. `k6/world.js` has the same rules for the content of the jobs.

Of each 100 jobs in a row:

    40 go to 4 large tenants      100,000 jobs each at 1M jobs, 10 projects
    30 go to 96 medium tenants    3,125 jobs each at 1M jobs, 3 projects
    30 go to 1 small tenant       always 30 jobs, one project. The next 100 jobs have a new small tenant

So the number of tenants grows with the jobs: 100 + 1M / 100 = 10,100 at 1M jobs. There is a comparison for every 10
jobs: 100,000 at 1M jobs."""

import uuid

LARGE, MEDIUM = 4, 96
BUSY = LARGE + MEDIUM
JOBS_PER_SMALL_TENANT = 100
JOBS_PER_COMPARISON = 10
PROJECTS = {"large": 10, "medium": 3, "small": 1}
HOSTS = {"large": 40, "medium": 10, "small": 2}
SCOPES = ("large", "medium", "small")
_NAMESPACE = uuid.UUID("6f0d1c52-3a0e-4a55-9d5e-0b7c1f3f7a10")


def tenants_at(jobs: int) -> int:
    """How many tenants there are when the database has so many jobs."""
    return BUSY + -(-jobs // JOBS_PER_SMALL_TENANT)


def comparisons_at(jobs: int) -> int:
    return jobs // JOBS_PER_COMPARISON


def scope_of(tenant: int) -> str:
    return "large" if tenant < LARGE else "medium" if tenant < BUSY else "small"


def tenant_id(tenant: int) -> uuid.UUID:
    return uuid.uuid5(_NAMESPACE, str(tenant))


def token(tenant: int) -> str:
    """It opens only the test instance, which listens on this computer. `k6/world.js` makes the same."""
    return f"perf-tenant-{tenant}"


def tokens(count: int) -> list:
    """The tenants for the section `static-authn-plugin` of the configuration of the server."""
    return [
        {"token": token(number), "identity": {
            "subject_id": str(uuid.uuid5(_NAMESPACE, f"user {number}")), "subject_tenant_id": str(tenant_id(number)),
            "token_scopes": ["*"],
        }} for number in range(count)
    ]
