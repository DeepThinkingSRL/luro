'''Optional two-person dialogue coverage for the studio recipe runner.'''
import math


def direct(actors, lines, duration):
    '''Build a master and timed reverse shots without crossing the action axis.'''
    if len(actors) != 2 or not 0.1 <= duration <= 600:
        raise ValueError('Expected two stationary actors and a duration in seconds')
    cast = {}
    for actor in actors:
        keys = actor['keys']
        if not keys or any(k['position'] != keys[0]['position'] for k in keys):
            raise ValueError('Dialogue coverage requires stationary blocking')
        x, y, z = keys[0]['position']
        cast[actor['target']] = [x, y + 0.22, z]
    if len(cast) != 2:
        raise ValueError('Duplicate actor')
    a, b = cast.values()
    dx, dz = b[0] - a[0], b[2] - a[2]
    span = math.hypot(dx, dz)
    if span < 0.5:
        raise ValueError('Separate the actors before directing the shot')
    nx, nz = -dz / span, dx / span
    if nz < 0:
        nx, nz = -nx, -nz
    mid = [(p + q) / 2 for p, q in zip(a, b)]
    def add(p, scale, height):
        return [p[0] + nx * scale, p[1] + height, p[2] + nz * scale]
    shots = [(0, add(mid, max(4.2, span * 1.35), 0.32), mid, 38)]
    speaker = None
    for line in sorted(lines, key=lambda row: row['time']):
        name, t = line.get('speaker', 'Narrator'), line['time']
        if name == 'Narrator':
            continue
        if name not in cast or not 0 <= t < duration:
            raise ValueError('Invalid dialogue cue')
        if t - shots[-1][0] < 2 or duration - t < 1.2 or name == speaker:
            continue
        target = cast[name]
        listener = b if target is a else a
        behind = [v + (v - w) * 0.85 / span for v, w in zip(listener, target)]
        eye = add(behind, 1.18, 0.23)
        shots.append((t, eye, target, 26))
        speaker = name
    def camera(shot, time):
        _, eye, target, fov = shot
        return dict(time=time, camera_pos=eye, camera_target=target, fov_degrees=fov)
    cameras = [camera(s, s[0]) for s in shots] + [camera(shots[-1], duration)]
    focus = [dict(time=t, distance=math.dist(p, q)) for t, p, q, _ in shots]
    return dict(cameras=cameras, cuts=[s[0] for s in shots[1:]],
                lens=dict(handheld=0.22, focus=focus, strength=0.95, range=1.25))
