"""A window to look at: window.py NAME TITLE COLOUR X Y W H LOG. A text field above a coloured area; what happens goes to LOG.
The right button copies a text and opens a menu that is a window of its own. SIGUSR1 makes it copy something as well."""
import os
import signal
import sys
import gi
gi.require_version("Gdk", "3.0")
gi.require_version("Gtk", "3.0")
from gi.repository import Gdk, GLib, Gtk

name, title, colour, x, y, w, h, log = sys.argv[1:]
x, y, w, h = int(x), int(y), int(w), int(h)
GLib.set_prgname(name)
Gdk.set_program_class(name)
out = open(log, "a", buffering=1)
win, field, area = Gtk.Window(title=title), Gtk.Entry(), Gtk.EventBox()
css = Gtk.CssProvider()
css.load_from_data(f"window, .menu {{ background: {colour}; }} entry {{ min-height: 40px; font-size: 20px; }} .menu {{ background: #0000ff; }}".encode())
Gtk.StyleContext.add_provider_for_screen(Gdk.Screen.get_default(), css, 900)
field.connect("changed", lambda e: print("text", e.get_text(), file=out))
area.add_events(Gdk.EventMask.BUTTON_PRESS_MASK | Gdk.EventMask.SCROLL_MASK)
menu = Gtk.Window(type=Gtk.WindowType.POPUP)
menu.get_style_context().add_class("menu")
menu.set_default_size(60, 60)


def press(_, e):
    print("press", e.button, round(e.x_root) - x, round(e.y_root) - y, file=out)
    if e.button == 3:
        Gtk.Clipboard.get(Gdk.SELECTION_CLIPBOARD).set_text(f"copied from {name}", -1)
        menu.show()
        menu.move(round(e.x_root), round(e.y_root))
    else:
        menu.hide()


area.connect("button-press-event", press)
area.connect("scroll-event", lambda _, e: print("scroll", e.direction.value_nick, file=out))
box = Gtk.VBox()
box.pack_start(field, False, False, 0)
box.pack_start(area, True, True, 0)
win.add(box)
win.connect("destroy", Gtk.main_quit)
win.set_default_size(w, h)
win.set_decorated("WAYLAND_DISPLAY" not in os.environ)  # there, places are counted from the window's own corner
win.show_all()
win.move(x, y)
field.grab_focus()


def copy():
    Gtk.Clipboard.get(Gdk.SELECTION_CLIPBOARD).set_text(f"secret of {name}", -1)
    print("copied", file=out)
    return True


GLib.unix_signal_add(GLib.PRIORITY_DEFAULT, signal.SIGUSR1, copy)
GLib.idle_add(lambda: print("up", file=out))
Gtk.main()
