namespace BatteryTrack.Collection;

internal sealed class SamplerWorker
{
    private static readonly TimeSpan Interval = TimeSpan.FromSeconds(30);
    private readonly BatteryReader _reader;
    private readonly SampleStore _store;
    private System.Threading.Timer? _timer;
    private int _busy;

    public event EventHandler<BatterySample>? SampleTaken;

    public SamplerWorker(BatteryReader reader, SampleStore store)
    {
        _reader = reader;
        _store = store;
    }

    public void Start()
    {
        _timer = new System.Threading.Timer(_ => Tick(), null, TimeSpan.FromSeconds(2), Interval);
    }

    public void Stop()
    {
        _timer?.Dispose();
        _timer = null;
    }

    private void Tick()
    {
        if (Interlocked.Exchange(ref _busy, 1) != 0) return;
        try
        {
            var sample = _reader.Read();

            // Only persist when something visible changes. Recording a flat
            // percentage every 30 seconds produces stair-stepped lines and a
            // much larger file; power-state changes are kept so the graph can
            // still switch line color at the exact plug/unplug point.
            var latest = _store.Latest();
            if (latest is null ||
                sample.Percent != latest.Percent ||
                sample.AcOnline != latest.AcOnline ||
                sample.Charging != latest.Charging)
            {
                _store.Append(sample);
            }

            // Tray text still updates on every read, even when nothing is stored.
            SampleTaken?.Invoke(this, sample);
        }
        catch (Exception ex)
        {
            // A failed sample must never take down the tray app.
            System.Diagnostics.Debug.WriteLine(ex);
        }
        finally
        {
            Volatile.Write(ref _busy, 0);
        }
    }
}
