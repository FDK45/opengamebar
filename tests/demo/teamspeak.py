"""Stand-in for TeamSpeak's ClientQuery: whoever is named in the given file is talking."""
import socket
import sys
import threading


def serve(connection):
    connection.sendall(b"TS3 Client\n\rselected schandlerid=1\n\r")
    for line in connection.makefile():
        line = line.strip()
        answer = ""
        if line == "currentschandlerid":
            answer = "schandlerid=1\n\r"
        elif line == "whoami":
            answer = "clid=1 cid=1\n\r"
        elif line == "clientlist -voice":
            name = open(sys.argv[1]).read().strip()
            answer = f"clid=1 cid=1 client_nickname=Me client_flag_talking=0|clid=2 cid=1 client_nickname={name or 'Alex'} client_flag_talking={int(bool(name))}\n\r"
        elif line.startswith("clientvariable"):
            answer = "clid=2 client_is_muted=0\n\r"
        connection.sendall(f"{answer}error id=0 msg=ok\n\r".encode())


server = socket.create_server(("127.0.0.1", 25639))
while True:
    threading.Thread(target=serve, args=(server.accept()[0],), daemon=True).start()
