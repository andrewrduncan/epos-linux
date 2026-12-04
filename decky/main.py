"""GSP Control Decky backend: a thin bridge to the gsp-control binary.

All audio work (PipeWire EQ / 7.1 / mic chain) lives in gsp-control; this only calls
`gsp-control --state` and `gsp-control --set <json>` as the logged-in user.
"""
import asyncio
import json
import os
import pwd

import decky

BIN = os.path.join(decky.DECKY_USER_HOME, ".local", "bin", "gsp-control")


def _user():
    return pwd.getpwnam(decky.DECKY_USER)


def _env():
    u = _user()
    home = decky.DECKY_USER_HOME
    env = {k: v for k, v in os.environ.items() if not k.startswith("XDG_")}
    env.update(
        HOME=home,
        USER=u.pw_name,
        XDG_RUNTIME_DIR=f"/run/user/{u.pw_uid}",
        XDG_CONFIG_HOME=os.path.join(home, ".config"),
        XDG_DATA_HOME=os.path.join(home, ".local", "share"),
        PATH="/usr/local/bin:/usr/bin:/bin",
    )
    return env


def _demote():
    # If Decky ever runs us as root, still act as the user so settings and PipeWire match.
    if os.geteuid() == 0:
        u = _user()
        os.setgid(u.pw_gid)
        os.setuid(u.pw_uid)


class Plugin:
    async def _main(self):
        self.lock = asyncio.Lock()
        decky.logger.info(f"GSP Control overlay ready (binary: {BIN})")

    async def _run(self, *args):
        if not os.path.exists(BIN):
            raise RuntimeError(f"gsp-control not installed at {BIN}")
        async with self.lock:
            p = await asyncio.create_subprocess_exec(
                BIN, *args,
                stdout=asyncio.subprocess.PIPE,
                stderr=asyncio.subprocess.PIPE,
                env=_env(),
                preexec_fn=_demote,
            )
            out, err = await p.communicate()
        if p.returncode != 0:
            msg = err.decode(errors="replace").strip()
            decky.logger.error(f"gsp-control {args[0]} failed: {msg}")
            raise RuntimeError(msg or "gsp-control failed")
        return json.loads(out)

    async def get_state(self):
        return await self._run("--state")

    async def set_values(self, patch: dict):
        return await self._run("--set", json.dumps(patch))

    async def _unload(self):
        pass
