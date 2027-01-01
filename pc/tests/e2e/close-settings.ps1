# Chiude la finestra di configurazione come farebbe la X. Va cercata per titolo: il
# processo ha anche finestre di servizio, che non devono ricevere la chiusura.
param([uint32]$ProcessId)
Add-Type @"
using System;
using System.Runtime.InteropServices;
using System.Text;
public static class Windows {
    delegate bool Callback(IntPtr window, IntPtr data);
    [DllImport("user32.dll")] static extern bool EnumWindows(Callback callback, IntPtr data);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr window, StringBuilder text, int size);
    [DllImport("user32.dll")] static extern bool PostMessage(IntPtr window, uint message, IntPtr w, IntPtr l);
    public static void Close(uint process) {
        EnumWindows((window, data) => {
            uint owner;
            GetWindowThreadProcessId(window, out owner);
            var title = new StringBuilder(100);
            GetWindowText(window, title, 100);
            if (owner == process && title.ToString() == "DashboardPC") PostMessage(window, 0x10, IntPtr.Zero, IntPtr.Zero);
            return true;
        }, IntPtr.Zero);
    }
}
"@
[Windows]::Close($ProcessId)
