"""kith_host — the running host's local API for the commands that ask it (kith group/bot, kith invite): the owner token
over the host's local endpoint (kith_hostlocal, which says which host, or none). The bin scripts that call it: kith-group, kith-people. (kith-auth keeps its own copy of the two functions.)"""


def host_call(method, body):
    """(answer, None), or (None, why it couldn't be reached): over the host's local endpoint (kith_hostlocal), never TCP."""
    import kith_hostlocal
    return kith_hostlocal.call(method, body, 30)
