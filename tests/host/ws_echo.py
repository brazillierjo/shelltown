#!/usr/bin/env python3
"""Small WebSocket echo server on 127.0.0.1, standard library only (RFC 6455).

Used to check the development transport of web/src/core/transport.ts in a real tab, without the engine.
A received text frame is sent back as is. The {"t":"close"} frame closes the connection, to test reconnection.
Usage: ws_echo.py <port>
"""
import base64
import hashlib
import socket
import struct
import sys
import threading

GUID = b"258EAFA5-E914-47DA-95CA-C5AB0DC85B11"


def read_exact(conn, n):
    data = b""
    while len(data) < n:
        chunk = conn.recv(n - len(data))
        if not chunk:
            raise ConnectionError
        data += chunk
    return data


def send_text(conn, payload):
    length = len(payload)
    if length < 126:
        header = struct.pack("!BB", 0x81, length)
    elif length < 65536:
        header = struct.pack("!BBH", 0x81, 126, length)
    else:
        header = struct.pack("!BBQ", 0x81, 127, length)
    conn.sendall(header + payload)


def serve(conn):
    request = b""
    while b"\r\n\r\n" not in request:
        chunk = conn.recv(4096)
        if not chunk:
            return
        request += chunk
    headers = {}
    for line in request.decode("latin1").split("\r\n")[1:]:
        if ":" in line:
            key, value = line.split(":", 1)
            headers[key.strip().lower()] = value.strip()
    accept = base64.b64encode(hashlib.sha1(headers["sec-websocket-key"].encode() + GUID).digest()).decode()
    conn.sendall(f"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n".encode())
    send_text(conn, b'{"t":"bonjour-ws","origin":"' + headers.get("origin", "").encode() + b'"}')
    try:
        while True:
            first, second = read_exact(conn, 2)
            opcode = first & 0x0F
            length = second & 0x7F
            if length == 126:
                length = struct.unpack("!H", read_exact(conn, 2))[0]
            elif length == 127:
                length = struct.unpack("!Q", read_exact(conn, 8))[0]
            mask = read_exact(conn, 4) if second & 0x80 else b"\0\0\0\0"
            data = bytearray(read_exact(conn, length))
            for i in range(length):
                data[i] ^= mask[i % 4]
            if opcode == 8:
                return
            if opcode == 1:
                if bytes(data) == b'{"t":"close"}':
                    return
                # A frame may carry several lines: the client must split them.
                if bytes(data) == b'{"t":"deux-lignes"}':
                    send_text(conn, b'{"ligne":1}\n{"ligne":2}\n')
                    continue
                send_text(conn, bytes(data))
    finally:
        conn.close()


def main():
    server = socket.socket()
    server.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    server.bind(("127.0.0.1", int(sys.argv[1])))
    server.listen(8)
    while True:
        conn, _ = server.accept()
        threading.Thread(target=serve, args=(conn,), daemon=True).start()


if __name__ == "__main__":
    main()
