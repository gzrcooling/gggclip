#!/usr/bin/env python3
"""Run a packaged GGGclip under a private Xvfb, DBus and temporary profile.

Needs the dependencies of x11-check.sh plus python3-xlib and python3-psutil.
Run with python3 scripts/x11-performance.py /usr/bin/gggclip.
"""
import json
import math
import os
from pathlib import Path
import sqlite3
import subprocess as sp
import sys
import tempfile
import time


def isolated(binary):
    with tempfile.TemporaryDirectory(prefix="gggclip-perf-") as directory:
        home = Path(directory)
        (home / "run").mkdir(mode=0o700)
        env = {k: v for k, v in os.environ.items() if k in (
            "PATH", "LANG", "LC_ALL", "WEBKIT_DISABLE_DMABUF_RENDERER"
        )}
        # Use a fixed locale rather than Python's implicit LC_CTYPE override.
        env.update(LC_ALL="C", HOME=directory, XDG_CONFIG_HOME=str(home / "config"),
                   XDG_DATA_HOME=str(home / "data"), XDG_CACHE_HOME=str(home / "cache"),
                   XDG_RUNTIME_DIR=str(home / "run"), XDG_SESSION_TYPE="x11", GDK_BACKEND="x11")
        # The parent never connects to DISPLAY or touches a clipboard.
        sp.run(["xvfb-run", "-a", "-s", "-screen 0 1280x860x24 -nolisten tcp",
                "dbus-run-session", "--", sys.executable, "-c",
                "import runpy,sys;runpy.run_path(sys.argv[1])['measure'](sys.argv[2])",
                str(Path(__file__).resolve()), binary], cwd=directory, env=env, check=True, timeout=180)


def summary(values):
    samples = sorted(values)
    def percentile(p):
        return round(samples[math.ceil(len(values) * p) - 1], 2)
    return dict(n=len(samples), p50_ms=percentile(0.5), p95_ms=percentile(0.95),
                max_ms=percentile(1))


def measure(binary):
    import psutil
    from Xlib import X, display, error

    home = Path.home()
    assert home == Path.cwd() and home.name.startswith("gggclip-perf-")
    session = display.Display()
    root = session.screen().root
    clients = session.intern_atom("_NET_CLIENT_LIST")
    title = session.intern_atom("_NET_WM_NAME")
    db = home / "data/com.ggzrcooling.gggclipboard/history.sqlite3"
    log = open(home / "test.log", "wb")
    clock = time.perf_counter

    def start(*args):
        return sp.Popen(args, stdout=log, stderr=sp.STDOUT)

    def wait(predicate, seconds=10):
        limit = clock() + seconds
        while clock() < limit:
            value = predicate()
            if value:
                return value
            time.sleep(0.005)
        raise TimeoutError(f"{predicate} timed out")

    def window(needle="GGGclip"):
        prop = root.get_full_property(clients, X.AnyPropertyType)
        for wid in prop.value if prop else []:
            w = session.create_resource_object("window", wid)
            try:
                name = w.get_full_property(title, X.AnyPropertyType)
                if not name or w.get_attributes().map_state != X.IsViewable:
                    continue
                text = name.value.decode("utf8", "replace")
                if needle is None or (needle == text if isinstance(needle, str) else text in needle):
                    return w
            except error.XError:
                continue
        return None

    def painted(w):
        # A mapped GTK surface can be blank. Detect a nonuniform header,
        # not the completion of asynchronous thumbnail or OCR work.
        try:
            origin = root.translate_coords(w, 0, 0)
            data = root.get_image(origin.x, origin.y, 400, 88, X.ZPixmap, 0xffffffff).data
            return len(set(data[::16])) > 30
        except error.XError:
            return False

    def key(combination):
        return start("xdotool", "key", "--delay", "8", combination)

    def stop(p):
        if p.poll() is None:
            p.terminate()
            p.wait(timeout=6)

    def resources(app):
        main = psutil.Process(app.pid)
        processes = [main] + main.children(recursive=True)
        result = dict(parent_rss_mib=0, tree_pss_mib=0, processes=0, cpu_s=0)
        for p in processes:
            try:
                with p.oneshot():
                    mem = p.memory_full_info()
                    cpu = p.cpu_times()
                    if p == main:
                        result["parent_rss_mib"] = mem.rss / 2**20
                    result["tree_pss_mib"] += mem.pss / 2**20
                    result["cpu_s"] += cpu.user + cpu.system
                    result["processes"] += 1
            except psutil.NoSuchProcess:
                continue
        return {k: round(v, 3) for k, v in result.items()}

    def idle(app):
        time.sleep(1.5)
        before = resources(app)
        begin = clock()
        time.sleep(6)
        after = resources(app)
        cpu = (after.pop("cpu_s") - before["cpu_s"]) * 100 / (clock() - begin)
        after["idle_cpu_pct_one_core"] = round(cpu, 2)
        return after

    def focused():
        active = root.get_full_property(session.intern_atom("_NET_ACTIVE_WINDOW"), X.AnyPropertyType)
        w = window()
        return bool(w and active and w.id == active.value[0])

    def toggle(show):
        # Report failed first attempts separately from the latency of successes.
        if bool(window()) == show:
            raise RuntimeError(f"unexpected initial window state before show={show}")
        for attempt in range(3):
            focus = focused()
            begin = clock()
            proc = key("ctrl+shift+v")
            try:
                if show:
                    w = wait(window, 2)
                    wait(lambda: painted(w), 2)
                else:
                    wait(lambda: not window(), 2)
            except TimeoutError:
                proc.wait(3)
                result["toggle_timeouts"].append(dict(show=show, focused_before=focus,
                                                    visible_after=bool(window()), attempt=attempt + 1))
                if bool(window()) == show:
                    return None
                continue
            elapsed = (clock() - begin) * 1000
            assert proc.wait(3) == 0
            time.sleep(0.35)
            return elapsed if not attempt else None
        raise TimeoutError("failed to reach requested panel state after three attempts")

    wm = start("openbox")
    app = None
    result = {"toggle_timeouts": []}
    try:
        time.sleep(0.75)
        begin = clock()
        app = start(binary, "--autostart")
        wait(lambda: db.exists() and (home / "config/autostart/GGGclip.desktop").exists())
        result["first_db_and_login_entry_ms"] = round(1000 * (clock() - begin), 2)
        time.sleep(1.5)
        assert app.poll() is None and not window(None)
        begin = clock()
        key("ctrl+shift+v").wait()
        guide = wait(lambda: window(["GGGclip Settings", "GGGclip 设置"]))
        wait(lambda: painted(guide))
        result["first_guide_ms"] = round(1000 * (clock() - begin), 2)
        time.sleep(0.7)
        key("Escape").wait()
        wait(window)
        time.sleep(1.5)
        toggle(False)
        conn = sqlite3.connect(db.as_uri() + "?mode=ro", uri=True)
        # Distinct copies, one at a time. Each latency includes xclip startup
        # and polling through an independent read-only SQLite connection.
        for size, samples in [(128, 30), (64 * 1024, 12), (1024 * 1024, 4)]:
            latencies = []
            for i in range(samples):
                payload = f"probe {size} {i} ".ljust(size, "X").encode()
                last = conn.execute("SELECT coalesce(max(id), 0) FROM clips").fetchone()[0]
                begin = clock()
                sp.run(["xclip", "-selection", "clipboard"], input=payload, check=True,
                       stdout=sp.DEVNULL, stderr=log, timeout=5)
                def inserted():
                    return conn.execute("SELECT id FROM clips WHERE id>? AND length(text)=?",
                                        (last, size)).fetchone()
                wait(inserted, 15)
                latencies.append(1000 * (clock() - begin))
                time.sleep(0.07)
            result[f"capture_{size}_bytes"] = summary(latencies)
        result["count"] = conn.execute("SELECT count(*) FROM clips").fetchone()[0]
        assert result["count"] == 46
        conn.close()
        result["hidden"] = idle(app)
        result["initial_reopen_ms"] = toggle(True)
        result["visible"] = idle(app)
        opening, closing, checkpoints = [], [], []
        for i in range(25):
            if (latency := toggle(False)) is not None:
                closing.append(latency)
            if (latency := toggle(True)) is not None:
                opening.append(latency)
            if i in (4, 14, 24):
                checkpoints.append(resources(app))
        result.update(show=summary(opening), hide=summary(closing), after_5_15_25=checkpoints)
        toggle(False)
        result["hidden_after_cycles"] = idle(app)
        stop(app)
        starts = []
        for _ in range(6):
            time.sleep(0.75)
            begin = clock()
            app = start(binary)
            w = wait(window)
            wait(lambda: painted(w))
            starts.append((clock() - begin) * 1000)
            time.sleep(0.65)
            stop(app)
            wait(lambda: not window())
        result["restart_warm_cache"] = summary(starts)
        # A rapid producer can replace the previous clipboard payload before
        # a watcher has processed the notification. Count distinct persisted items.
        app = start(binary, "--autostart")
        time.sleep(2)
        result["burst"] = {}
        with sqlite3.connect(db.as_uri() + "?mode=ro", uri=True) as conn:
            for interval in (600, 250, 100):
                prefix = f"burst-{interval}:"
                begin = clock()
                sent = []
                for i in range(10):
                    time.sleep(max(0, begin + i * interval / 1000 - clock()))
                    sent.append(clock())
                    sp.run(["xclip", "-selection", "clipboard"], input=f"{prefix}{i}".encode(),
                           stdout=sp.DEVNULL, stderr=log, check=True, timeout=5)
                time.sleep(4)
                received = [row[0] for row in conn.execute(
                    "SELECT text FROM clips WHERE text LIKE ? ORDER BY id", (prefix + "%",)
                )]
                result["burst"][interval] = dict(
                    mean_interval_ms=round((sent[-1] - sent[0]) / 9 * 1000, 1),
                    sent=10, persisted=len(received), indices=[int(t.split(":")[1]) for t in received],
                )
        print(json.dumps(result, indent=2), flush=True)
    except Exception:
        print(json.dumps(result), file=sys.stderr)
        log.flush()
        print((home / "test.log").read_text(errors="replace")[-1500:], file=sys.stderr)
        raise
    finally:
        if app is not None:
            stop(app)
        stop(wm)
        session.close()
        log.close()


if __name__ == "__main__":
    isolated(str(Path(sys.argv[1] if len(sys.argv) > 1 else "/usr/bin/gggclip").resolve(strict=True)))
