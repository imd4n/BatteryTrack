using System.Runtime.InteropServices;

namespace BatteryTrack.UI;

internal static class DarkTitleBar
{
    // Attribute 20 on Windows 10 20H1+ / Windows 11; older builds used 19.
    private const int UseImmersiveDarkMode = 20;
    private const int UseImmersiveDarkModeOld = 19;

    [DllImport("dwmapi.dll")]
    private static extern int DwmSetWindowAttribute(IntPtr hwnd, int attribute, ref int value, int size);

    public static void Apply(IntPtr handle)
    {
        int enabled = 1;
        if (DwmSetWindowAttribute(handle, UseImmersiveDarkMode, ref enabled, sizeof(int)) != 0)
            DwmSetWindowAttribute(handle, UseImmersiveDarkModeOld, ref enabled, sizeof(int));
    }
}
