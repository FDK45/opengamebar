"""Musik-Player fuer den Test: meldet ueber MPRIS den Zustand, der in der angegebenen Datei steht."""
import sys

from gi.repository import Gio, GLib

XML = """<node><interface name="org.mpris.MediaPlayer2.Player">
<method name="Play"/><method name="Pause"/><method name="PlayPause"/><method name="Next"/><method name="Previous"/>
<property name="PlaybackStatus" type="s" access="read"/><property name="Metadata" type="a{sv}" access="read"/>
</interface></node>"""


def read(_bus, _sender, _path, _interface, name):
    if name == "PlaybackStatus":
        return GLib.Variant("s", open(sys.argv[1]).read().strip())
    return GLib.Variant("a{sv}", {"xesam:title": GLib.Variant("s", "Song"), "xesam:artist": GLib.Variant("as", ["Band"])})


def call(_bus, _sender, _path, _interface, method, _arguments, invocation):
    playing = open(sys.argv[1]).read().strip() == "Playing"
    if method in ("Play", "Pause", "PlayPause"):
        on = method == "Play" or method == "PlayPause" and not playing
        open(sys.argv[1], "w").write("Playing" if on else "Paused")
    invocation.return_value(None)


bus = Gio.bus_get_sync(Gio.BusType.SESSION)
bus.register_object("/org/mpris/MediaPlayer2", Gio.DBusNodeInfo.new_for_xml(XML).interfaces[0], call, read, None)
Gio.bus_own_name_on_connection(bus, "org.mpris.MediaPlayer2.spotify", 0, None, None)
GLib.MainLoop().run()
