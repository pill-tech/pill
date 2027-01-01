#!/usr/bin/env python3
"""`opencode` for the bare standby tests (opencode.rs): `--version` says a
2.x, and `serve --port P --hostname H` listens on H:P (0: any free port),
says so, and forwards every connection to the in-test fake server
(FAKE_OPENCODE_UPSTREAM, host:port).
Says its argv (FAKE_OPENCODE_ARGV, JSON) and pid (FAKE_OPENCODE_PIDFILE)."""
import json
import os
import socket
import sys
import threading

if '--version' in sys.argv:
    print('2.1.2')
    sys.exit(0)


def put(name, body):
    path = os.environ.get(name)
    if path:
        with open(path, 'w') as f:
            f.write(body)


put('FAKE_OPENCODE_ARGV', json.dumps(sys.argv))
put('FAKE_OPENCODE_PIDFILE', str(os.getpid()))
port = int(sys.argv[sys.argv.index('--port') + 1])
host = sys.argv[sys.argv.index('--hostname') + 1]
up_host, up_port = os.environ['FAKE_OPENCODE_UPSTREAM'].rsplit(':', 1)


def pipe(src, dst):
    try:
        while True:
            data = src.recv(65536)
            if not data:
                break
            dst.sendall(data)
    except OSError:
        pass
    for s in (src, dst):
        try:
            s.shutdown(socket.SHUT_RDWR)
        except OSError:
            pass


listener = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
listener.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
listener.bind((host, port))
listener.listen(64)
print('opencode server listening on http://%s:%d' % listener.getsockname()[:2], flush=True)
while True:
    conn, _ = listener.accept()
    upstream = socket.create_connection((up_host, int(up_port)))
    threading.Thread(target=pipe, args=(conn, upstream), daemon=True).start()
    threading.Thread(target=pipe, args=(upstream, conn), daemon=True).start()
