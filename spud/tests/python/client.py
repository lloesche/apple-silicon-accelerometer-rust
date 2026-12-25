"""A client of spud's memory that uses macimu's own functions. Run by
tests/macimu.rs: client.py CHECK NAME [ARGUMENT]"""

import struct
import sys
import time
from multiprocessing import resource_tracker
from multiprocessing.shared_memory import SharedMemory

sys.dont_write_bytecode = True
from original import spu


def attach(name):
    """Opens a segment without taking its name away at exit."""
    try:
        return SharedMemory(name=name, track=False)
    except TypeError:  # before Python 3.13
        shm = SharedMemory(name=name)
        resource_tracker.unregister(shm._name, 'shared_memory')
        return shm


def fresh(size):
    """Memory as Python would have made it."""
    shm = SharedMemory(create=True, size=size)
    try:
        return bytearray(shm.size)
    finally:
        shm.close()
        shm.unlink()


def axis(i, k):
    """The value tests/macimu.rs puts on axis k of report i."""
    v = (i * 2654435761 + k * 40503) % 2**32
    return v - 2**32 if v >= 2**31 else v


def moment(i):
    return 1000.1 + i * 0.00125


def same(name, decimation):
    """Writes the reports that spud was given with macimu's functions, and
    wants the same bytes; then reads spud's with macimu's functions."""
    reports = 9000 * decimation
    kept = range(decimation - 1, reports, decimation)

    ring = fresh(spu.SHM_SIZE)
    for i in kept:
        spu.shm_write_sample(ring, axis(i, 0), axis(i, 1), axis(i, 2), moment(i))
    want = [(moment(i), *(axis(i, k) / 65536 for k in range(3))) for i in kept][-spu.RING_CAP:]
    for suffix, read, timed in (
            ('', spu.shm_read_new, spu.shm_read_new_accel_timed),
            ('_gyro', spu.shm_read_new_gyro, spu.shm_read_new_gyro_timed)):
        shm = attach(name + suffix)
        assert bytes(shm.buf) == bytes(ring), f'{suffix or "accel"}: other bytes'
        assert timed(shm.buf, 0) == (want, len(kept)), suffix
        assert read(shm.buf, 0) == ([w[1:] for w in want], len(kept)), suffix
        assert read(shm.buf, len(kept) - 5)[0] == [w[1:] for w in want[-5:]], suffix
        assert read(shm.buf, len(kept)) == ([], len(kept)), suffix
        shm.close()

    light = fresh(spu.SHM_ALS_SIZE)
    for n in range(3):
        spu.shm_snap_write(light, bytes((n + b) % 256 for b in range(spu.ALS_REPORT_LEN)))
    shm = attach(name + '_als')
    assert bytes(shm.buf) == bytes(light), 'light: other bytes'
    data, count = spu.shm_snap_read(shm.buf, 0, spu.ALS_REPORT_LEN)
    assert (data[0], len(data), count) == (2, 122, 3)
    shm.close()

    lid = fresh(spu.SHM_LID_SIZE)
    struct.pack_into('<f', lid, spu.SHM_SNAP_HDR, 113.0)
    struct.pack_into('<I', lid, 0, 1)
    shm = attach(name + '_lid')
    assert bytes(shm.buf) == bytes(lid), 'lid: other bytes'
    assert struct.unpack('<f', spu.shm_snap_read(shm.buf, 0, 4)[0])[0] == 113.0
    shm.close()


def follow(name, last):
    """Reads as fast as it can while spud writes sample after sample, each
    with its number on every axis and as its time."""
    shm = attach(name)
    print('ready', flush=True)
    total = batches = 0
    end = time.monotonic() + 30
    while total < last:
        assert time.monotonic() < end, f'only {total} samples came'
        samples, total = spu.shm_read_new_accel_timed(shm.buf, total)
        if not samples:
            continue
        batches += 1
        numbers = [t for t, *_ in samples]
        for t, *xyz in samples:
            assert xyz == [t / 65536] * 3, f'a torn sample: {t} {xyz}'
        assert numbers == [numbers[0] + i for i in range(len(numbers))], 'a gap in a batch'
        assert numbers[-1] >= total, f'{total} counted, but {numbers[-1]} is the newest'
    assert batches > 100, f'only {batches} batches: nothing was read while it was written'
    shm.close()


def touch(name):
    """Opens and closes a segment the plain way, which takes its name away."""
    SharedMemory(name=name).close()


if __name__ == '__main__':
    check, name, *rest = sys.argv[1:]
    {'same': same, 'follow': follow, 'touch': touch}[check](name, *map(int, rest))
