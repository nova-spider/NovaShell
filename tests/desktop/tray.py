# Windows tray-icon 0.27 callback test. Scope every message to the spawned test process.
import ctypes as c
import os
import subprocess
import sys
import tempfile
import time
from ctypes import wintypes as w

user = c.windll.user32
pid = int(sys.argv[1])
found = {}
@c.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)
def visit(hwnd, _):
    owner = w.DWORD()
    user.GetWindowThreadProcessId(hwnd, c.byref(owner))
    if owner.value == pid:
        name = c.create_unicode_buffer(256)
        user.GetClassNameW(hwnd, name, 256)
        if name.value == 'tray_icon_app':
            found['tray'] = hwnd
        user.GetWindowTextW(hwnd, name, 256)
        if name.value == 'NovaShell':
            found['main'] = hwnd
    return True

user.EnumWindows(visit, 0)
assert 'tray' in found and 'main' in found, found
def wait_visible(visible):
    for _ in range(100):
        if bool(user.IsWindowVisible(found['main'])) == visible:
            return
        time.sleep(.03)
    raise AssertionError('expected window visibility ' + str(visible))

wait_visible(False)
if len(sys.argv) > 2:
    with tempfile.TemporaryDirectory() as folder:
        env = dict(os.environ, NOVASHELL_CONFIG_DIR=folder, WEBVIEW2_USER_DATA_FOLDER=folder)
        subprocess.run([sys.argv[2]], env=env, timeout=6, check=True)
    wait_visible(True)
    assert not user.IsIconic(found['main'])
    print('Verified second launch exited and restored the original window')
else:
    assert user.PostMessageW(found['tray'], 6002, 0, 0x0202)
    wait_visible(True)
    print('Verified hidden window and native tray restore')
