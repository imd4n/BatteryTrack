using System.Globalization;
using System.Text;

namespace BatteryTrack.Collection;

internal sealed class SampleStore
{
    private static readonly TimeSpan Retention = TimeSpan.FromDays(7);
    private readonly object _sync = new();
    private readonly string _path;
    private readonly List<BatterySample> _samples = new();
    private DateTime _lastPruneDate = DateTime.MinValue;

    public SampleStore()
    {
        var dir = Path.Combine(
            Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),
            "BatteryTrack");
        Directory.CreateDirectory(dir);
        _path = Path.Combine(dir, "samples.csv");
        LoadAndPrune();
    }

    public string FilePath => _path;

    public BatterySample[] Snapshot()
    {
        lock (_sync)
        {
            return _samples.ToArray();
        }
    }

    public BatterySample? Latest()
    {
        lock (_sync)
        {
            return _samples.Count == 0 ? null : _samples[^1];
        }
    }

    public void Append(BatterySample sample)
    {
        lock (_sync)
        {
            var line = string.Join(',',
                sample.Timestamp.ToString("O", CultureInfo.InvariantCulture),
                sample.Percent.ToString(CultureInfo.InvariantCulture),
                sample.TemperatureC?.ToString("0.0", CultureInfo.InvariantCulture) ?? string.Empty,
                sample.AcOnline ? "1" : "0",
                sample.Charging ? "1" : "0");

            using (var writer = new StreamWriter(_path, append: true, new UTF8Encoding(false)))
                writer.WriteLine(line);

            _samples.Add(sample);

            if (DateTime.Today != _lastPruneDate)
            {
                PruneLocked();
                RewriteFileLocked();
                _lastPruneDate = DateTime.Today;
            }
        }
    }

    private void LoadAndPrune()
    {
        lock (_sync)
        {
            _samples.Clear();
            if (File.Exists(_path))
            {
                foreach (var line in File.ReadLines(_path))
                {
                    if (TryParse(line, out var sample))
                        _samples.Add(sample);
                }
            }
            else
            {
                File.WriteAllText(
                    _path,
                    "Timestamp,Percent,TemperatureC,AcOnline,Charging" + Environment.NewLine,
                    new UTF8Encoding(false));
            }

            PruneLocked();
            RewriteFileLocked();
            _lastPruneDate = DateTime.Today;
        }
    }

    private void PruneLocked()
    {
        var cutoff = DateTimeOffset.Now - Retention;
        _samples.RemoveAll(s => s.Timestamp < cutoff);
    }

    private void RewriteFileLocked()
    {
        var sb = new StringBuilder();
        sb.AppendLine("Timestamp,Percent,TemperatureC,AcOnline,Charging");
        foreach (var s in _samples)
        {
            sb.Append(s.Timestamp.ToString("O", CultureInfo.InvariantCulture)).Append(',')
              .Append(s.Percent.ToString(CultureInfo.InvariantCulture)).Append(',')
              .Append(s.TemperatureC?.ToString("0.0", CultureInfo.InvariantCulture) ?? string.Empty).Append(',')
              .Append(s.AcOnline ? '1' : '0').Append(',')
              .Append(s.Charging ? '1' : '0').AppendLine();
        }
        File.WriteAllText(_path, sb.ToString(), new UTF8Encoding(false));
    }

    private static bool TryParse(string line, out BatterySample sample)
    {
        sample = null!;
        if (string.IsNullOrWhiteSpace(line) || line.StartsWith("Timestamp,", StringComparison.Ordinal))
            return false;

        var parts = line.Split(',');
        if (parts.Length < 5) return false;
        if (!DateTimeOffset.TryParse(parts[0], CultureInfo.InvariantCulture, DateTimeStyles.RoundtripKind, out var timestamp))
            return false;
        if (!int.TryParse(parts[1], NumberStyles.Integer, CultureInfo.InvariantCulture, out int percent))
            return false;

        double? temp = null;
        if (!string.IsNullOrWhiteSpace(parts[2]) &&
            double.TryParse(parts[2], NumberStyles.Float, CultureInfo.InvariantCulture, out double parsedTemp))
            temp = parsedTemp;

        sample = new BatterySample(timestamp, percent, temp, parts[3] == "1", parts[4] == "1");
        return true;
    }
}
