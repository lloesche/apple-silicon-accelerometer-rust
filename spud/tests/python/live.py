"""spud beside macimu's own sensor worker, on the real sensors: both have to
give the same samples at the same times. Takes about ten seconds.

    python3 live.py PATH_TO_SPUD

With sudo where macOS refuses the sensors without.
"""

import multiprocessing
import re
import signal
import struct
import subprocess
import sys
import time
from multiprocessing.shared_memory import SharedMemory

sys.dont_write_bytecode = True
from client import attach
from original import spu

SPUD = (spu.SHM_NAME, spu.SHM_NAME_GYRO, spu.SHM_NAME_ALS, spu.SHM_NAME_LID)
MACIMU = tuple(f'spud_live{n}' for n in range(4))
SIZES = (spu.SHM_SIZE, spu.SHM_SIZE, spu.SHM_ALS_SIZE, spu.SHM_LID_SIZE)

failures = []


def check(ok, text):
    print('ok    ' if ok else 'FAILED', text)
    if not ok:
        failures.append(text)


def exists(name):
    try:
        attach(name).close()
        return True
    except FileNotFoundError:
        return False


def settings():
    """What the sensors' drivers are set to."""
    text = subprocess.run(['ioreg', '-r', '-c', 'AppleSPUHIDDriver', '-w0', '-d1'],
                          capture_output=True, text=True, check=True).stdout
    return re.findall(r'"(?:PrimaryUsage|ReportInterval|SensorProperty\w*)" = \S+', text)


def compare_motion(what, ours, theirs):
    a = {t: v for t, *v in spu.shm_read_new_accel_timed(ours.buf, 0)[0]}
    b = {t: v for t, *v in spu.shm_read_new_accel_timed(theirs.buf, 0)[0]}
    if not a or not b:
        check(False, f'{what}: {len(a)} samples from spud, {len(b)} from macimu')
        return
    # Only the time that both were reading, a little in from its ends.
    lo, hi = max(min(a), min(b)) + 0.1, min(max(a), max(b)) - 0.1
    a = {t: v for t, v in a.items() if lo < t < hi}
    b = {t: v for t, v in b.items() if lo < t < hi}
    both = a.keys() & b.keys()
    check(len(a) > 100 and a == b,
          f'{what}: {len(a)} samples from spud, {len(b)} from macimu, {len(both)} at the '
          f'same times, {sum(a[t] == b[t] for t in both)} of those equal')
    if a:
        print(f'       {len(a) / (hi - lo):.0f} a second, the last:',
              *(f'{v:+.4f}' for v in a[max(a)]))


def show_light_and_lid(who, light, lid):
    """These report when they like, so none is no failure."""
    raw, n = spu.shm_snap_read(light.buf, 0, spu.ALS_REPORT_LEN)
    value = f'{struct.unpack_from("<f", raw, 40)[0]:.3f}' if raw else 'none'
    print(f'       light, {who}: {n} reports, value {value}')
    raw, n = spu.shm_snap_read(lid.buf, 0, 4)
    angle = struct.unpack('<f', raw)[0] if raw else 'none'
    print(f'       lid, {who}: {n} reports, angle {angle}')


def side_by_side(daemon, own):
    """Runs macimu's worker beside the daemon and compares."""
    end = time.monotonic() + 5
    while not all(map(exists, SPUD)):
        if daemon.poll() is not None or time.monotonic() > end:
            check(False, 'spud did not start sharing')
            return
        time.sleep(0.05)
    for name, size in zip(MACIMU, SIZES):
        own.append(SharedMemory(name=name, create=True, size=size))
    names = dict(zip(('gyro_shm_name', 'als_shm_name', 'lid_shm_name'), MACIMU[1:]))
    worker = multiprocessing.get_context('spawn').Process(
        target=spu.sensor_worker, args=(MACIMU[0], 0), kwargs=dict(names, decimation=1),
        daemon=True)
    worker.start()
    try:
        print('       reading for 6 seconds: tap the table, move the lid a little')
        time.sleep(6)
        cpu = subprocess.run(['ps', '-o', 'time=', '-p', str(daemon.pid)],
                             capture_output=True, text=True).stdout.strip()
        ours = [attach(name) for name in SPUD]
        compare_motion('accelerometer', ours[0], own[0])
        compare_motion('gyroscope', ours[1], own[1])
        show_light_and_lid('spud', *ours[2:])
        show_light_and_lid('macimu', *own[2:])
        print(f'       processor time spud took: {cpu}')
        for shm in ours:
            shm.close()
    finally:
        worker.kill()
        worker.join()


def main(spud):
    if any(map(exists, SPUD)):
        sys.exit('stop spud, and programs that use macimu, first')
    before = settings()
    daemon = subprocess.Popen([spud, '--decimation', '1'])
    own = []
    try:
        side_by_side(daemon, own)
    finally:
        daemon.send_signal(signal.SIGTERM)
        code = daemon.wait(timeout=5)
        for shm in own:
            shm.close()
            shm.unlink()
    check(code == 0, f'spud stopped with {code}')
    check(not any(map(exists, SPUD)), 'spud took its segments with it')
    after = settings()
    check(after == before, 'the drivers have their settings back')
    if after != before:
        print('       before:', *before)
        print('       after: ', *after)
    sys.exit(1 if failures else 0)


if __name__ == '__main__':
    main(sys.argv[1])
