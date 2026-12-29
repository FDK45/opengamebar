"""Stands in for the Stats API of Rocket League: fake-rocket-league.py <port> <file with menu|play|replay|end>"""
import json, socket, sys, time

server = socket.create_server(("127.0.0.1", int(sys.argv[1])))
while True:
    player, _ = server.accept()
    try:
        while True:
            now = open(sys.argv[2]).read().strip()
            if now != "menu":
                teams = [{"TeamNum": n, "Score": n} for n in range(2)]
                game = {"Teams": teams, "TimeSeconds": 200, "bOvertime": False, "bReplay": now == "replay", "bHasWinner": now == "end"}
                # like the game: one object after the other, with the data packed as text
                player.sendall(json.dumps({"Event": "UpdateState", "Data": json.dumps({"Players": [], "Game": game})}).encode())
            time.sleep(0.2)
    except OSError:
        player.close()
