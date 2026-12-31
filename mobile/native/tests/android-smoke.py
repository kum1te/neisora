"""Use only a fresh, isolated Android 15 AVD named neisora, with no accounts."""
import io
import re
import subprocess
import time
import wave
import xml.etree.ElementTree as ET
from pathlib import Path


PACKAGE = "local.kumite.vesper"
APK = Path(__file__).resolve().parents[3] / "artifacts/mobile-android/neisora-x86_64-debug.apk"


def adb(*args, data=None, timeout=120):
    result = subprocess.run(
        ["adb", "-P", "5049", "-s", "emulator-5586", *args],
        input=data, capture_output=True, timeout=timeout, check=True,
    )
    return result.stdout.decode("utf8", errors="replace").strip()


def shell(*args):
    return adb("shell", *args)


def fixture():
    buf = io.BytesIO()
    with wave.open(buf, "wb") as audio:
        audio.setparams((1, 2, 16000, 0, "NONE", "NONE"))
        audio.writeframes(bytes(16000 * 2 * 180))
    return buf.getvalue()


def bounds(label, timeout=90):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        dump = adb("exec-out", "uiautomator", "dump", "/dev/tty")
        start = dump.find("<?xml")
        end = dump.find("</hierarchy>")
        if start >= 0 and end > start:
            tree = ET.fromstring(dump[start:end+len("</hierarchy>")])
            for node in tree.iter("node"):
                if node.get("package") != PACKAGE:
                    continue
                if label in (node.get("text"), node.get("content-desc")):
                    return tuple(map(int, re.findall(r"\d+", node.get("bounds"))))
        time.sleep(1)
    raise RuntimeError("Missing control: " + label)


def tap(label):
    x, y, right, bottom = bounds(label)
    shell("input", "tap", str((x + right)//2), str((y + bottom)//2))


def hold(label):
    x, y, right, bottom = bounds(label)
    point = [str((x + right)//2), str((y + bottom)//2)]
    shell("input", "swipe", *point, *point, "850")


def playback(track, playing):
    expected = "PLAYING(3)" if playing else "PAUSED(2)"
    deadline = time.monotonic() + 90
    while time.monotonic() < deadline:
        state = shell("dumpsys", "media_session")
        if PACKAGE in state and "description=" + track in state:
            match = re.search(r"state=PlaybackState \{state=" + re.escape(expected) + r", position=(\d+)", state)
            if match:
                return int(match.group(1))
        time.sleep(1)
    raise RuntimeError(f"No {expected} MediaSession for {track}")


def verify_controls():
    tap("FixtureA")
    playback("FixtureA", True)
    # Pause before dumping accessibility nodes. A moving seek bar prevents
    # UI Automator from detecting an idle view hierarchy on Android 15.
    time.sleep(3)
    shell("cmd", "media_session", "dispatch", "pause")
    first = playback("FixtureA", False)
    if first < 1000:
        raise RuntimeError("Playback did not advance")
    bounds("Свернуть")
    tap("Текст песни")
    bounds("Second marker")
    tap("Текст позже")
    time.sleep(0.5)
    tap("Second marker")
    time.sleep(0.5)
    if abs(playback("FixtureA", False) - 30500) > 50:
        raise RuntimeError("Timed line did not respect the 500 ms offset")
    tap("Сбросить смещение")
    print("Timed LRC and exact seek verified", flush=True)
    shell("input", "swipe", "360", "250", "360", "750", "350")
    bounds("Мои треки")
    hold("FixtureA")
    tap("В конец очереди")
    _, y, _, bottom = bounds("Воспроизведение")
    shell("input", "swipe", "180", str((y+bottom)//2), "180", str(y-450), "350")
    bounds("Свернуть")
    print("Swipe down/up and advancing playback verified", flush=True)
    tap("Очередь")
    # The current item and the explicit duplicate must both survive.
    def queue_titles():
        dump = adb("exec-out", "uiautomator", "dump", "/dev/tty")
        return re.findall(r'text="(Fixture[AB])"', dump)[:3]
    if queue_titles() != ["FixtureA", "FixtureB", "FixtureA"]:
        raise RuntimeError("Missing manual duplicate")
    hold("FixtureB")
    tap("На позицию ниже")
    if queue_titles() != ["FixtureA", "FixtureA", "FixtureB"]:
        raise RuntimeError("Wrong occurrence moved")
    tap("Действия с очередью")
    tap("Отменить изменение")
    if queue_titles() != ["FixtureA", "FixtureB", "FixtureA"]:
        raise RuntimeError("Queue undo failed")
    tap("Обложка")
    print("Manual repeat, move and undo verified", flush=True)
    tap("Следующий")
    playback("FixtureB", True)
    shell("input", "keyevent", "3")
    time.sleep(3)
    shell("cmd", "media_session", "dispatch", "pause")
    paused = playback("FixtureB", False)
    shell("cmd", "media_session", "dispatch", "play")
    playback("FixtureB", True)
    time.sleep(3)
    shell("cmd", "media_session", "dispatch", "pause")
    if playback("FixtureB", False) < paused + 1000:
        raise RuntimeError("No progress after background resume")
    print("Next, background media controls and resume verified", flush=True)
    shell("cmd", "media_session", "dispatch", "play")
    playback("FixtureB", True)
    pid = shell("pidof", PACKAGE).strip()
    try:
        result = shell("run-as", PACKAGE, "am", "stopservice", "--user", "0",
                       "-n", PACKAGE + "/.PlaybackService")
    except subprocess.CalledProcessError as error:
        response = (error.stdout + error.stderr).decode("utf8", errors="replace")
        if error.returncode == 255 and "Service stopped" in response.splitlines():
            # Android 15 am can report a completed stop on stderr with code 255.
            # The audio/session postconditions below must still pass.
            result = "Service stopped"
        else:
            save_stop_failure(error)
            raise RuntimeError("Service stop command failed") from error
    if "Service stopped" not in result:
        raise RuntimeError("Playback service did not stop")
    verify_service_stopped(pid)


def save_stop_failure(error):
        # This harness accepts only a disposable AVD with synthetic tracks.
        # Retain transport output locally so a failed stop is diagnosable.
        output = APK.parent / "service-stop-failure.txt"
        output.write_text(
            f"ADB exit code: {error.returncode}\n"
            + error.stdout.decode("utf8", errors="replace") + "\n"
            + error.stderr.decode("utf8", errors="replace") + "\n"
            + shell("dumpsys", "activity", "services", PACKAGE),
            encoding="utf8",
        )


def verify_service_stopped(pid):
    deadline = time.monotonic() + 15
    while True:
        session = shell("dumpsys", "media_session")
        configurations = shell("dumpsys", "audio").splitlines()
        active = any(re.search(r"u/pid:\d+/" + re.escape(pid) + r"\b", line)
                     and "state:started" in line for line in configurations)
        # MediaSessionService retains UID/package history after session removal.
        registered = re.search(r"^\s*package=" + re.escape(PACKAGE) + r"\s*$", session, re.MULTILINE)
        if not registered and not active:
            break
        if time.monotonic() >= deadline:
            raise RuntimeError("Audio or media session survived service destruction")
        time.sleep(0.5)
    if shell("pidof", PACKAGE).strip() != pid:
        raise RuntimeError("App process exited instead of stopping playback")
    print("Service destruction stops audio without killing the app", flush=True)


def main():
    if adb("emu", "avd", "name").splitlines()[0] != "neisora":
        raise RuntimeError("Expected the disposable neisora emulator")
    if shell("getprop", "ro.kernel.qemu") != "1" or shell("getprop", "sys.boot_completed") != "1":
        raise RuntimeError("Emulator is not ready")
    if PACKAGE in shell("pm", "list", "packages", PACKAGE):
        raise RuntimeError("Use a fresh AVD. Existing app data must be left intact.")
    if "Success" not in adb("install", str(APK), timeout=240):
        raise RuntimeError("Install failed")
    print("Installed debug APK", flush=True)
    shell("run-as", PACKAGE, "mkdir", "-p", "files/Music")
    for name in ("FixtureA", "FixtureB"):
        adb("shell", "-T", "run-as", PACKAGE, "sh", "-c",
            "'cat > files/Music/" + name + ".wav'", data=fixture())
    adb("shell", "-T", "run-as", PACKAGE, "sh", "-c",
        "'cat > files/Music/FixtureA.lrc'",
        data=b"[00:00.00]First marker\n[00:30.00]Second marker\n[01:00.00]Third marker\n")
    shell("am", "start", "-W", "-n", PACKAGE + "/.MainActivity")
    verify_controls()


if __name__ == "__main__":
    main()
