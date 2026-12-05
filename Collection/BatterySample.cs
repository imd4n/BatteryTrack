namespace BatteryTrack.Collection;

internal sealed record BatterySample(
    DateTimeOffset Timestamp,
    int Percent,
    double? TemperatureC,
    bool AcOnline,
    bool Charging);
