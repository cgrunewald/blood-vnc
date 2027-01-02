"""A window for window.mjs: app.py notes|inbox X Y W H. Its keys and clicks are real."""
import sys
import gi
gi.require_version("Gdk", "3.0")
gi.require_version("Gtk", "3.0")
from gi.repository import Gdk, GLib, Gtk

what, (x, y, w, h) = sys.argv[1], map(int, sys.argv[2:])
title = what.capitalize()
GLib.set_prgname(title)
Gdk.set_program_class(title)
Gtk.Settings.get_default().set_property("gtk-cursor-blink", False)
Gtk.Settings.get_default().set_property("gtk-enable-animations", False)
paper, bar = ("#fff3ec", "#ff93ae") if what == "notes" else ("#d8f5ea", "#7fd9b8")
css = Gtk.CssProvider()
css.load_from_data(f"""
window, textview text, .row {{ background: {paper}; color: #441d1c; }}
decoration {{ box-shadow: none; border: none; margin: 0; border-radius: 0; }}
headerbar {{ background: {bar}; border: none; border-radius: 0; box-shadow: none; min-height: 44px; }}
headerbar .title {{ font: 500 22px Fredoka, sans-serif; color: #441d1c; }}
textview, label.row {{ font: 500 26px Fredoka, sans-serif; caret-color: #e85a58; }}
label.row {{ padding: 14px 22px; border-bottom: 2px solid #a8dcc8; }}
""".encode())
Gtk.StyleContext.add_provider_for_screen(Gdk.Screen.get_default(), css, 900)
win, head = Gtk.Window(title=title), Gtk.HeaderBar(title=title)
win.set_titlebar(head)
if what == "notes":
    text = Gtk.TextView(left_margin=24, top_margin=20, pixels_below_lines=10)
    text.get_buffer().set_text("Picnic on Saturday\n- blankets\n- lemonade\n- ")
    win.add(text)
else:
    rows = Gtk.VBox()
    for line in ("Bank: your statement", "Dentist: see you Monday", "Mum: call me back?", "Payroll: January", "Landlord: about the sink"):
        row = Gtk.Label(label=line, xalign=0)
        row.get_style_context().add_class("row")
        rows.pack_start(row, False, False, 0)
    win.add(rows)
win.connect("destroy", Gtk.main_quit)
win.set_default_size(w, h)
win.show_all()
win.move(x, y)
Gtk.main()
