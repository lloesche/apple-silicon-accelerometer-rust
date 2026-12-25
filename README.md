<p align="center">
  <img src="assets/spud.png" width="280" alt="A smiling potato in red shorts, riding a wave on a surfboard">
</p>

# spud

A small daemon that reads the accelerometer, gyroscope, light sensor and lid
angle of Apple Silicon MacBooks and shares them with other programs in
memory. The memory is laid out as in
[olvvier/apple-silicon-accelerometer](https://github.com/olvvier/apple-silicon-accelerometer)
(macimu), so that Python programs written for that can read it. macimu is also
where we learned how to reach these sensors.

## Install

**[Download the installer](https://github.com/lloesche/apple-silicon-accelerometer-rust/releases/latest)**
(`spud-VERSION.pkg`) and open it. It is signed, and notarised by Apple.

`spud` then runs in the background, from every login on; System Settings lists
it as "spud (SPU Daemon)" under Login Items. To see what the sensors feel, type
this in Terminal:

    spud-top

`sudo spud-uninstall` removes it all.

The installer asks for an administrator, because it installs for the whole Mac.
`spud` itself runs as your user if that can read the sensors. If only root can,
it runs as root, and its clients then need `sudo`. If nobody can, nothing is
installed.

## Building it yourself

    make
    target/release/spud

It runs until Ctrl-C. `--decimation N` keeps one motion report in N (8 unless
given, about 100 samples a second). On an M4 Max with macOS 27.3 it does not
need root; where macOS refuses the sensors, try `sudo`.

### Running it all the time

    make install

installs `spud` as a service of your user, without root: it starts now and at
every login, and again after a crash. The same command updates it. macOS may
tell you about a new background item; System Settings lists it under Login
Items. The program goes to `~/.local/bin/spud`, the log to
`~/Library/Logs/spud.log`.

    make uninstall

stops it and removes these files. Only one user's `spud` can share the sensors
at a time.

### Building the installer

    make pkg

makes `target/release/spud-VERSION.pkg`, with `spud` and `spud-top`. On the Mac
it is opened on, it finds out whether the user can read the sensors, or only
root, by having macOS start `spud --check` as it would start the service.

The package has the daemon in a small app without a window, "spud (SPU Daemon)".
That way System Settings lists it by that name, and not by the name of whoever
signed it.

It does not go over a `make install`: run `make uninstall` first.

Other people's Macs refuse a downloaded installer that is not signed and
checked by Apple. That takes a paid Apple Developer account and its two
"Developer ID" certificates; [build.sh](spud/macos/pkg/build.sh) says how to
name them.

## The dashboard

    spud-top

shows live how the Mac leans, moves and turns, how often a second it swings,
the bumps it felt, the angle of the lid, and the light. `q` quits. An ordinary
terminal of 80 by 24 has room for everything.

## Reading from Python

macimu's `shm_read_*` and `shm_snap_read` functions work unchanged. The memory
is for the user who runs `spud`, and for root: if `spud` runs with `sudo`, so
must its clients.

```python
import time
from multiprocessing.shared_memory import SharedMemory
from macimu._spu import SHM_NAME, shm_read_new_accel_timed

shm = SharedMemory(name=SHM_NAME, track=False)  # track: Python 3.13 or later
total = 0
while True:
    samples, total = shm_read_new_accel_timed(shm.buf, total)
    for t, x, y, z in samples:
        print(f'{t:.3f}  {x:+.4f} {y:+.4f} {z:+.4f} g')
    time.sleep(0.05)
```

Without `track=False`, Python removes the segment's name when the client
exits. `spud` puts it up again within about two seconds.

`macimu.IMU()` does not read from `spud`: it removes the segments and starts a
sensor worker of its own. `spud` keeps running, and puts its own up again after
that program has exited.

The layout is described in [layout.rs](spud/src/layout.rs).

## Notes

- Apple does not document these sensors. An update of macOS can break this.
- `make test-pkg` tries the installer's scripts in a temporary folder, all but
  what only root may do.
- `make test` needs `python3` and a copy of macimu, to check that its functions
  read and write the same bytes. It is looked for next to this folder:
  `git clone https://github.com/olvvier/apple-silicon-accelerometer` there, or
  say where it is with `MACIMU=PATH`. `make test-sensors` compares the two on the
  real sensors.

## License

MIT, see [LICENSE](LICENSE).
