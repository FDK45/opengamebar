"""Adds captions and the measured music volume to the recording of record.sh.

Usage: python compose.py <folder of record.sh> <target folder>     Needs Pillow and ffmpeg.
"""
import pathlib
import subprocess
import sys

from PIL import Image, ImageDraw, ImageFont

SOURCE, TARGET = map(pathlib.Path, sys.argv[1:3])
WIDTH, HEIGHT, BAR, FPS = 1280, 720, 150, 30
BACK, TEXT, WEAK, LINE, ACCENT = (20, 20, 21), (240, 240, 238), (150, 150, 148), (52, 52, 54), (242, 122, 53)
SPAN = 9.0  # seconds of the volume curve


def font(size, bold=False):
    for name in ["NotoSans-Bold.ttf", "segoeuib.ttf"] if bold else ["NotoSans-Regular.ttf", "segoeui.ttf"]:
        for folder in ["/usr/share/fonts/truetype/noto/", "C:/Windows/Fonts/"]:
            if pathlib.Path(folder + name).exists():
                return ImageFont.truetype(folder + name, size)
    raise SystemExit("no font found")


marks = [line.split(" ", 1) for line in (SOURCE / "marks").read_text().splitlines()]
start = float(marks[0][0]) + 0.15  # until the first picture is grabbed
captions = [(float(t) - start, text) for t, text in marks[1:] if text not in ("end", "cut", "uncut")]
# what lies between "cut" and "uncut" is not shown
cut, uncut = (next(float(t) - start for t, text in marks if text == word) for word in ("cut", "uncut"))
length = float(marks[-1][0]) - start - 0.8 - (uncut - cut)
volume = [(float(t) - start, float(v.rstrip("%"))) for t, v in (line.split() for line in (SOURCE / "volume").read_text().splitlines() if line.count(" ") == 1 and "%" in line)]
large, small, value = font(26, True), font(17), font(34, True)


def panel(now):
    image = Image.new("RGB", (WIDTH, BAR), BACK)
    draw = ImageDraw.Draw(image)
    text, since = next(((x, now - t) for t, x in reversed(captions) if t <= now), ("", 9))
    fade = min(1.0, since / 0.25)
    color = tuple(int(b + (c - b) * fade) for b, c in zip(BACK, TEXT))
    first, _, rest = text.partition(". ")
    draw.text((40, 34), first + ("." if rest else ""), font=large, fill=color)
    draw.text((40, 78), rest, font=large, fill=color)
    left, right, top, bottom = 760, 1120, 34, 118
    draw.line([(left, bottom), (right, bottom)], fill=LINE, width=2)
    draw.line([(left, top), (right, top)], fill=LINE, width=1)
    points = [(right - (now - t) / SPAN * (right - left), bottom - v / 100 * (bottom - top)) for t, v in volume if now - SPAN < t <= now]
    if len(points) > 1:
        draw.line(points, fill=ACCENT, width=4, joint="curve")
        x, y = points[-1]
        draw.ellipse([x - 6, y - 6, x + 6, y + 6], fill=ACCENT)
    current = next((v for t, v in reversed(volume) if t <= now), 80)
    draw.text((1145, 40), f"{current:.0f} %", font=value, fill=TEXT)
    draw.text((1145, 86), "Music", font=small, fill=WEAK)
    return image


video = TARGET / "demo.mp4"


def title(name, head, lines):
    """A still card before and after the recording"""
    image = Image.new("RGB", (WIDTH, HEIGHT + BAR), BACK)
    draw = ImageDraw.Draw(image)
    middle = (HEIGHT + BAR) // 2
    draw.text((WIDTH // 2, middle - 90), head, font=font(84, True), fill=TEXT, anchor="mm")
    draw.rectangle([WIDTH // 2 - 60, middle - 22, WIDTH // 2 + 60, middle - 16], fill=ACCENT)
    for i, line in enumerate(lines):
        draw.text((WIDTH // 2, middle + 40 + i * 50), line, font=font(32), fill=WEAK, anchor="mm")
    image.save(SOURCE / name)
    return str(SOURCE / name)


intro = title("intro.png", "OpenGameBar", ["Volume, voice chat and clips, over your game"])
outro = title("outro.png", "OpenGameBar", ["Free and open source, for Windows and Linux", "github.com/FDK45/opengamebar"])
command = ["ffmpeg", "-v", "error", "-y", "-i", str(SOURCE / "raw.mkv"), "-f", "rawvideo", "-pix_fmt", "rgb24", "-s", f"{WIDTH}x{BAR}", "-r", str(FPS), "-i", "-"]
command += ["-loop", "1", "-framerate", str(FPS), "-t", "2.2", "-i", intro, "-loop", "1", "-framerate", str(FPS), "-t", "3.2", "-i", outro]
graph = f"[0:v]setpts=PTS-STARTPTS,select='not(between(t,{cut:.2f},{uncut:.2f}))',setpts=N/{FPS}/TB[a];[a][1:v]vstack=shortest=1,trim=duration={length:.2f},setsar=1,format=yuv420p[m];"
graph += "[2:v]fade=t=out:st=1.9:d=0.3,setsar=1,format=yuv420p[i];[3:v]fade=t=in:d=0.3,setsar=1,format=yuv420p[o];[i][m][o]concat=n=3[v]"
command += ["-filter_complex", graph, "-map", "[v]", "-c:v", "libx264", "-crf", "20", "-preset", "slow", "-movflags", "+faststart", str(video)]
encoder = subprocess.Popen(command, stdin=subprocess.PIPE)
for i in range(int(length * FPS)):
    now = i / FPS
    encoder.stdin.write(panel(now if now < cut else now + uncut - cut).tobytes())
encoder.stdin.close()
if encoder.wait():
    raise SystemExit("ffmpeg failed")
# GitHub plays no video from the repository inside a README, but it does show moving pictures
subprocess.run(["ffmpeg", "-v", "error", "-y", "-i", str(video), "-vf", "fps=12,scale=880:-1:flags=lanczos,split[a][b];[a]palettegen=max_colors=96:stats_mode=diff[p];[b][p]paletteuse=dither=none:diff_mode=rectangle", str(TARGET / "demo.gif")], check=True)

# still picture of the quick menu for the README
menu = next(t for t, text in captions if "Quick menu" in text) + 2.5
subprocess.run(["ffmpeg", "-v", "error", "-y", "-ss", f"{menu:.2f}", "-i", str(SOURCE / "raw.mkv"), "-frames:v", "1", str(TARGET / "menu.png")], check=True)

# picture for shared links, to be chosen in the settings of the repository
card = Image.new("RGB", (1280, 640), BACK)
picture = subprocess.run(["ffmpeg", "-v", "error", "-ss", f"{captions[1][0] + 1.5:.2f}", "-i", str(SOURCE / "raw.mkv"), "-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"], check=True, capture_output=True).stdout
card.paste(Image.frombytes("RGB", (WIDTH, HEIGHT), picture).crop((0, 0, 1280, 470)), (0, 0))
draw = ImageDraw.Draw(card)
draw.text((60, 496), "OpenGameBar", font=font(50, True), fill=TEXT)
draw.text((60, 566), "Volume per app, overlay, quick menu, clips. Open source, for Windows and Linux.", font=font(27), fill=WEAK)
draw.rectangle([0, 470, 1280, 474], fill=ACCENT)
card.save(TARGET / "social.png", optimize=True)
