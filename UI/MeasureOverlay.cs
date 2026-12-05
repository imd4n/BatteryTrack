using BatteryTrack.Collection;

namespace BatteryTrack.UI;

internal sealed class MeasureOverlay
{
    public enum DragTarget
    {
        None,
        Left,
        Right,
        Region
    }

    private BatterySample[] _samples = Array.Empty<BatterySample>();

    public DateTimeOffset LeftTime { get; set; }
    public DateTimeOffset RightTime { get; set; }

    public void SetSamples(BatterySample[] samples)
    {
        _samples = samples ?? Array.Empty<BatterySample>();
        if (_samples.Length == 0) return;

        DateTimeOffset min = _samples[0].Timestamp;
        DateTimeOffset max = _samples[^1].Timestamp;

        if (LeftTime < min || LeftTime > max ||
            RightTime < min || RightTime > max ||
            LeftTime >= RightTime)
        {
            TimeSpan available = max - min;
            TimeSpan window = TimeSpan.FromMinutes(30);
            if (window > available) window = available;
            if (window <= TimeSpan.Zero) window = TimeSpan.FromSeconds(30);

            RightTime = max;
            LeftTime = max - window;
        }
    }

    public void Clamp(DateTimeOffset viewStart, DateTimeOffset viewEnd)
    {
        if (LeftTime < viewStart) LeftTime = viewStart;
        if (RightTime > viewEnd) RightTime = viewEnd;

        const long minWindow = TimeSpan.TicksPerSecond * 30;
        if (RightTime.Ticks - LeftTime.Ticks >= minWindow) return;

        if (LeftTime.Ticks + minWindow <= viewEnd.Ticks)
            RightTime = LeftTime.AddTicks(minWindow);
        else
            LeftTime = viewEnd.AddTicks(-minWindow);
    }

    public DragTarget HitTest(int x, int leftX, int rightX, int tolerance = 8)
    {
        if (Math.Abs(x - leftX) <= tolerance) return DragTarget.Left;
        if (Math.Abs(x - rightX) <= tolerance) return DragTarget.Right;
        if (x > leftX && x < rightX) return DragTarget.Region;
        return DragTarget.None;
    }

    public Measurement? Compute()
    {
        if (_samples.Length < 2) return null;

        var start = Nearest(_samples, LeftTime);
        var end = Nearest(_samples, RightTime);
        if (start is null || end is null) return null;

        double hours = (end.Timestamp - start.Timestamp).TotalHours;
        if (hours <= 0) return null;

        double rate = (end.Percent - start.Percent) / hours;
        TimeSpan? eta = null;
        if (rate < -0.05 && end.Percent > 0.5)
            eta = TimeSpan.FromHours(end.Percent / -rate);
        else if (rate > 0.05 && end.Percent < 99.5)
            eta = TimeSpan.FromHours((100 - end.Percent) / rate);

        return new Measurement(LeftTime, RightTime, start, end, rate, eta);
    }

    private static BatterySample? Nearest(BatterySample[] samples, DateTimeOffset target)
        => samples.MinBy(s => Math.Abs((s.Timestamp - target).Ticks));
}

internal sealed record Measurement(
    DateTimeOffset Start,
    DateTimeOffset End,
    BatterySample StartSample,
    BatterySample EndSample,
    double RatePercentPerHour,
    TimeSpan? TimeToTarget);
