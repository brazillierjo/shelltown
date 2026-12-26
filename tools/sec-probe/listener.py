#!/usr/bin/env python3
"""Minimal HTTP listener on the loopback: records the first line of each request.

Serves as a witness for webprobe.swift: whatever really gets through the CSP leaves a trace here.
Usage: listener.py <log> <port-file>
"""
import socket
import sys
import threading

log, portfile = sys.argv[1], sys.argv[2]
server = socket.socket()
server.bind(("127.0.0.1", 0))
server.listen(32)
open(portfile, "w").write(str(server.getsockname()[1]))
server.settimeout(14)


def serve(conn):
    try:
        line = conn.recv(2048).decode(errors="replace").split("\r\n")[0]
        open(log, "a").write(line + "\n")
        conn.sendall(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n\r\n")
    except OSError:
        pass
    conn.close()


try:
    while True:
        conn, _ = server.accept()
        threading.Thread(target=serve, args=(conn,), daemon=True).start()
except OSError:
    pass
