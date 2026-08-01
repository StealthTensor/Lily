// KWin script: reports the focused window to Lily over D-Bus.
//
// Wayland gives clients no way to ask which window is focused -- that is the
// compositor's business. KWin's scripting engine runs inside the compositor,
// so it can see the focus change and hand it to us.
//
// Loaded and unloaded by Lily at runtime via org.kde.kwin.Scripting.

var SERVICE = "com.stealthtensor.Lily";
var PATH = "/Tracker";
var IFACE = "com.stealthtensor.Lily.Tracker";

function report(window) {
    // Null arrives when focus lands on the desktop or during teardown. It is
    // reported as an empty app so Lily can close the interval in progress
    // rather than keeping it open and over-counting.
    if (!window) {
        callDBus(SERVICE, PATH, IFACE, "ActiveWindowChanged", "", "");
        return;
    }

    // resourceClass identifies the application, caption is the window title.
    // Both can be undefined for windows that are still being set up.
    var app = window.resourceClass || "";
    var title = window.caption || "";
    callDBus(SERVICE, PATH, IFACE, "ActiveWindowChanged", app, title);
}

workspace.windowActivated.connect(report);

// Report immediately so the first interval starts at load rather than at the
// next time the user switches windows.
report(workspace.activeWindow);
