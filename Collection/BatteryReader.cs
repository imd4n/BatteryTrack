using System.Globalization;
using System.Management;
using System.Runtime.InteropServices;

namespace BatteryTrack.Collection;

internal sealed class BatteryReader : IDisposable
{
    private readonly LhmTemperatureReader _lhm = new();

    [StructLayout(LayoutKind.Sequential)]
    private struct SystemPowerStatus
    {
        public byte ACLineStatus;
        public byte BatteryFlag;
        public byte BatteryLifePercent;
        public byte SystemStatusFlag;
        public int BatteryLifeTime;
        public int BatteryFullLifeTime;
    }

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool GetSystemPowerStatus(out SystemPowerStatus status);

    public BatterySample Read()
    {
        int percent = 255;
        bool acOnline = false;
        bool charging = false;

        if (GetSystemPowerStatus(out var status))
        {
            acOnline = status.ACLineStatus == 1;
            charging = (status.BatteryFlag & 0x08) != 0; // BATTERY_FLAG_CHARGING
            if (status.BatteryLifePercent != 255)
                percent = status.BatteryLifePercent;
        }

        if (percent is < 0 or > 100)
            percent = ReadPercentFromWmi() ?? 0;

        return new BatterySample(
            DateTimeOffset.Now,
            percent,
            ReadTemperature(),
            acOnline,
            charging);
    }

    private static int? ReadPercentFromWmi()
    {
        try
        {
            using var searcher = new ManagementObjectSearcher(@"root\CIMV2", "SELECT EstimatedChargeRemaining FROM Win32_Battery");
            foreach (var item in searcher.Get())
            {
                using (item)
                {
                    var value = item["EstimatedChargeRemaining"];
                    if (value is not null &&
                        int.TryParse(value.ToString(), NumberStyles.Integer, CultureInfo.InvariantCulture, out int result))
                        return result;
                }
            }
        }
        catch
        {
            // WMI is optional; GetSystemPowerStatus is the primary source.
        }
        return null;
    }

    private double? ReadTemperature()
    {
        (string Scope, string Query, string Property)[] candidates =
        {
            (@"root\WMI", "SELECT * FROM BatteryTemperature", "Temperature"),
            (@"root\WMI", "SELECT * FROM BatteryStatus", "Temperature"),
            (@"root\CIMV2", "SELECT * FROM Win32_Battery", "Temperature"),
        };

        foreach (var (scope, query, property) in candidates)
        {
            try
            {
                using var searcher = new ManagementObjectSearcher(scope, query);
                foreach (var item in searcher.Get())
                {
                    using (item)
                    {
                        var value = item[property];
                        if (value is null) continue;

                        double raw = Convert.ToDouble(value, CultureInfo.InvariantCulture);
                        double? celsius = NormalizeTemperature(raw);
                        if (celsius is >= 0 and <= 100)
                            return Math.Round(celsius.Value, 1);
                    }
                }
            }
            catch (ManagementException)
            {
                // Class or namespace not present on this machine; try the next candidate.
            }
            catch (UnauthorizedAccessException)
            {
                // No permission for this WMI class; try the next candidate.
            }
        }

        // WMI exposes no temperature on many laptops; fall back to reading the
        // battery device directly through LibreHardwareMonitorLib.
        return _lhm.Read();
    }

    public void Dispose()
    {
        _lhm.Dispose();
    }

    // WMI temperature units vary between drivers; try the common encodings.
    private static double? NormalizeTemperature(double raw)
    {
        if (raw is >= 0 and <= 100) return raw;                       // already °C
        if (raw is > 100 and <= 400) return raw - 273.15;             // Kelvin
        if (raw is > 400 and <= 1000) return raw / 10.0;              // deci-°C
        if (raw is > 1000 and <= 10000) return raw / 10.0 - 273.15;   // deci-Kelvin
        return null;
    }
}
