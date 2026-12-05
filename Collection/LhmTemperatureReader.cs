using LibreHardwareMonitor.Hardware;

namespace BatteryTrack.Collection;

/// <summary>
/// Fallback battery-temperature source for machines that don't expose the
/// root\WMI BatteryTemperature class. Uses LibreHardwareMonitorLib, which reads
/// the ACPI battery device directly (IOCTL_BATTERY_QUERY_INFORMATION).
/// </summary>
internal sealed class LhmTemperatureReader : IDisposable
{
    private readonly object _sync = new();
    private Computer? _computer;
    private bool _unavailable;

    public double? Read()
    {
        if (_unavailable) return null;

        lock (_sync)
        {
            if (_unavailable) return null;

            try
            {
                if (_computer is null)
                {
                    _computer = new Computer { IsBatteryEnabled = true };
                    _computer.Open();
                }

                foreach (IHardware hardware in _computer.Hardware)
                {
                    if (hardware.HardwareType != HardwareType.Battery) continue;

                    hardware.Update();
                    ISensor? sensor = hardware.Sensors.FirstOrDefault(
                        s => s.SensorType == SensorType.Temperature && s.Value.HasValue);

                    float? value = sensor?.Value;
                    if (value is > 0 and < 100 && !float.IsNaN(value.Value))
                        return Math.Round(value.Value, 1);
                }
            }
            catch (Exception ex)
            {
                // Hardware access can be restricted; disable this source instead of
                // failing every sample.
                System.Diagnostics.Debug.WriteLine($"LHM temperature read failed: {ex}");
                _unavailable = true;
                DisposeComputer();
            }
        }

        return null;
    }

    public void Dispose()
    {
        lock (_sync)
        {
            DisposeComputer();
        }
    }

    private void DisposeComputer()
    {
        _computer?.Close();
        _computer = null;
    }
}
