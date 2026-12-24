"""Exercise the installed APK on an isolated emulator and a loopback SSH stub."""
import re
import socket
import subprocess
import threading
import time
import xml.etree.ElementTree as ET
import paramiko


class Fixture(paramiko.ServerInterface):
    def check_auth_none(self, username):
        return paramiko.AUTH_SUCCESSFUL

    def check_channel_request(self, kind, chanid):
        return paramiko.OPEN_SUCCEEDED

    def check_channel_pty_request(self, *args):
        return True

    def check_channel_shell_request(self, channel):
        return True

    def check_channel_window_change_request(self, channel, width, height, *args):
        sizes.append((width, height))
        return True


def serve():
    with socket.create_server(("127.0.0.1", 2222)) as server:
        client, _ = server.accept()
        with paramiko.Transport(client) as transport:
            transport.add_server_key(paramiko.RSAKey.generate(2048))
            transport.start_server(server=Fixture())
            channel = transport.accept(30)
            if not ready.wait(30):
                return
            channel.sendall(b"line\r\n" * 80 + b"test $ ")
            while data := channel.recv(256):
                if b"\t" in data:
                    tab_received.set()
                channel.sendall(b"test $ ")


def shell(*args):
    return subprocess.check_output(["adb", "shell", *map(str, args)], text=True, timeout=15)


def screen():
    shell("uiautomator", "dump", "/sdcard/ui.xml")
    return list(ET.fromstring(shell("cat", "/sdcard/ui.xml")).iter("node"))


def bounds(node):
    return list(map(int, re.findall(r'\d+', node.get("bounds"))))


def tap(node):
    x, y, right, bottom = bounds(node)
    shell("input", "tap", (x+right)//2, (y+bottom)//2)
    time.sleep(.6)


def find(label):
    for _ in range(3):
        nodes = screen()
        for node in nodes:
            if label.lower() in node.get("text","").lower():
                return node
    raise AssertionError("Missing "+label+" in "+str([n.get("text") for n in nodes][:28]))


tab_received = threading.Event()
sizes = []
ready = threading.Event()
threading.Thread(target=serve, daemon=True).start()
subprocess.run(["adb","reverse","tcp:2222","tcp:2222"],check=True)
shell("settings","put","secure","show_ime_with_hard_keyboard",0)
tap(find("New session"))
fields = [n for n in screen() if n.get("class")=="android.widget.EditText"]
assert len(fields)>=4, "Login form unavailable"
for field, text in zip(fields[1:4], ["127.0.0.1","22","tester"]):
    tap(field)
    shell("input","text",text)
    time.sleep(.6)
    if "mInputShown=true" in shell("dumpsys","input_method"):
        shell("input","keyevent","BACK")
        time.sleep(.6)
shell("input","swipe",550,1500,550,700,250)
time.sleep(1)
tap(find("Save session"))
tap(find("tester@127.0.0.1:2222"))
shell("input","swipe",550,1500,550,700,250)
time.sleep(1)
tap(next(n for n in screen() if n.get("text","").lower()=="connect"))
tap(find("Trust host"))
shell("settings","put","secure","show_ime_with_hard_keyboard",1)
time.sleep(1)
before = bounds(find("Ctrl"))[3]
x1, y1, x2, y2 = bounds(find("Tab"))
ready.set()
time.sleep(1)
sizes.clear()
shell("input","tap",350,before//2)
time.sleep(4)
after = bounds(find("Ctrl"))[3]
print("Keyboard toolbar bottom",before,after,"PTY sizes",sizes)
ime = [line.strip() for line in shell("dumpsys","input_method").splitlines() if "mInputShown" in line or "mShowRequested" in line]
# WebView accessibility can cache old bounds. Tap Tab just above the
# actual keyboard window and verify the byte received at the remote PTY.
windows = shell("dumpsys", "window", "windows")
frames = re.findall(r"\btype=ime frame=\[0,(\d+)\]\[\d+,\d+\] visible=true", windows)
if not frames:
    frames = re.findall(r"\bmFrame=\[0,(\d+)\]", windows.split(" InputMethod}",1)[-1])[:1]
assert frames, str([l.strip() for l in windows.splitlines() if "type=ime " in l][:2])
top = int(frames[0])
assert 0 < top < before-100 and sizes, f"Keyboard or PTY did not resize: {before}, {top}, {sizes}, {ime}"
shell("input","tap",(x1+x2)//2,top-(y2-y1)//2)
assert tab_received.wait(5), f"Tab not received above IME: {top}, {before}, {after}, {sizes}, {x1}, {x2}"
