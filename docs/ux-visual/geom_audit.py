"""Pixel geometry audit for the UCAL v2 egui app over shot.ps1 captures.

Measures the shared chrome and per-page component metrics by scanning for
colour transitions, and prints them against the schema's target values.
Capture caveat: shot.ps1 crops the window's 8px shadow margin, so absolute x
coordinates are shifted; widths/heights are unaffected.
"""
import struct, zlib, sys

def px(path):
    data = open(path, 'rb').read()
    pos = 8; w = h = None; idat = b''
    while pos < len(data):
        ln = struct.unpack('>I', data[pos:pos+4])[0]; typ = data[pos+4:pos+8]
        if typ == b'IHDR': w, h = struct.unpack('>II', data[pos+8:pos+16])
        if typ == b'IDAT': idat += data[pos+8:pos+ln+8]
        pos += ln + 12
    raw = zlib.decompress(idat); out = []
    prev = bytearray(w*4); p = 0
    for y in range(h):
        f = raw[p]; p += 1; line = bytearray(raw[p:p+w*4]); p += w*4
        if f == 1:
            for i in range(4, len(line)): line[i] = (line[i]+line[i-4])&255
        elif f == 2:
            for i in range(len(line)): line[i] = (line[i]+prev[i])&255
        elif f == 3:
            for i in range(len(line)):
                a = line[i-4] if i >= 4 else 0
                line[i] = (line[i]+((a+prev[i])>>1))&255
        elif f == 4:
            for i in range(len(line)):
                a = line[i-4] if i >= 4 else 0; b = prev[i]; c = prev[i-4] if i >= 4 else 0
                pp = a+b-c; pa = abs(pp-a); pb = abs(pp-b); pc = abs(pp-c)
                pr = a if (pa <= pb and pa <= pc) else (b if pb <= pc else c)
                line[i] = (line[i]+pr)&255
        prev = line; out.append(bytes(line))
    return w, h, out

def near(c, t, tol=10):
    return all(abs(a-b) <= tol for a, b in zip(c, t))

def scan_col(rows, x, y0, y1, target, tol=10):
    """y positions where the pixel at column x matches target."""
    return [y for y in range(y0, y1) if near((rows[y][x*4], rows[y][x*4+1], rows[y][x*4+2]), target, tol)]

def runs(ys):
    """contiguous runs of y positions"""
    out = []
    for y in ys:
        if out and y == out[-1][1]+1: out[-1][1] = y
        else: out.append([y, y])
    return out

def audit(path):
    w, h, rows = px(path)
    TOP = (0x0a, 0x15, 0x18); BG = (0x07, 0x10, 0x12); LINE = (0x1a, 0x2e, 0x33)
    PANEL = (0x0d, 0x1a, 0x1d); PANEL2 = (0x11, 0x22, 0x26)
    print(f'== {path} {w}x{h}')
    # top bar height: column x=700, scan for the line/bg transition below the bar
    col = [(rows[y][700*4], rows[y][700*4+1], rows[y][700*4+2]) for y in range(0, 70)]
    bar_end = next((y for y in range(20, 70) if near(col[y], LINE, 14) or near(col[y], BG, 6)), None)
    print('  top bar fill rows (col 700):', runs(scan_col(rows, 700, 0, 60, TOP))[:1], '-> first non-TOP y:', bar_end)
    # sidebar width: row y=300, find the line vertical border
    row300 = [(rows[300][x*4], rows[300][x*4+1], rows[300][x*4+2]) for x in range(0, 340)]
    borders = [x for x in range(0, 340) if near(row300[x], LINE, 12)]
    print('  vertical line hits y=300 (x<340):', borders[:8])
    # inspector left border: scan from right
    row300r = [(rows[300][x*4], rows[300][x*4+1], rows[300][x*4+2]) for x in range(w-1, w-360, -1)]
    ins_border = next((w-1-i for i, c in enumerate(row300r) if near(c, LINE, 12)), None)
    print('  inspector border x (from right):', ins_border, '-> inspector width ~', w-1-ins_border if ins_border else '?')
    # status bar height: column 700 from bottom
    colb = [(rows[y][700*4], rows[y][700*4+1], rows[y][700*4+2]) for y in range(h-1, h-40, -1)]
    sbar = runs([h-1-i for i, c in enumerate(colb) if near(c, TOP)])
    print('  status bar fill runs (col 700):', sbar[:2], '(schema 26px + hairline)')
    # tab row: amber underline y range near x where tabs sit (find amber px in top bar)
    amber = [(x, y) for y in range(0, 48) for x in range(0, w, 2)
             if near((rows[y][x*4], rows[y][x*4+1], rows[y][x*4+2]), (0xf2, 0xb8, 0x4b), 22)]
    if amber:
        ys = sorted(set(y for _, y in amber)); xs = sorted(set(x for x, _ in amber))
        print('  amber rows in top bar:', ys[0], '-', ys[-1], '| amber x span:', xs[0], '-', xs[-1])
    return w, h, rows

if __name__ == '__main__':
    audit(sys.argv[1])
