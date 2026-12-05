using System.Drawing;

namespace BatteryTrack.UI;

internal static class Theme
{
    public static readonly Color Background = Color.FromArgb(18, 18, 20);
    public static readonly Color Panel = Color.FromArgb(28, 28, 31);
    public static readonly Color Grid = Color.FromArgb(55, 55, 60);
    public static readonly Color Text = Color.FromArgb(220, 220, 224);
    public static readonly Color SubtleText = Color.FromArgb(150, 150, 158);
    public static readonly Color BatteryLine = Color.FromArgb(78, 201, 223);
    public static readonly Color BatteryFill = Color.FromArgb(45, 78, 201, 223);
    public static readonly Color ChargingLine = Color.FromArgb(240, 140, 200);
    public static readonly Color ChargingFill = Color.FromArgb(45, 240, 140, 200);
    public static readonly Color TempLine = Color.FromArgb(232, 212, 139);
    public static readonly Color Marker = Color.FromArgb(120, 230, 160);
    public static readonly Color MarkerFill = Color.FromArgb(45, 120, 230, 160);
    public static readonly Color SelectionFill = Color.FromArgb(45, 150, 90, 190);
}
