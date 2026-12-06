#!/usr/bin/env python3
"""Spike FTP server (pyftpdlib): 127.0.0.1:2121, passive 2122-2130, root spikes/ftproot."""
import os

from pyftpdlib.authorizers import DummyAuthorizer
from pyftpdlib.handlers import FTPHandler
from pyftpdlib.servers import FTPServer

root = os.path.join(os.path.dirname(os.path.abspath(__file__)), "ftproot")
authorizer = DummyAuthorizer()
authorizer.add_user("skiffuser", "skiffpass", root, perm="elradfmwMT")

handler = FTPHandler
handler.authorizer = authorizer
handler.passive_ports = range(2122, 2131)
handler.banner = "SkiffFTPProbe (pyftpdlib)"

server = FTPServer(("127.0.0.1", 2121), handler)
print("ready", flush=True)
server.serve_forever()
