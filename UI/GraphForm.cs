using System.Globalization;
using BatteryTrack.Collection;

namespace BatteryTrack.UI;

internal sealed class GraphForm : Form
{
    private readonly GraphView _graph = new();
    private readonly Label _header = new();
    private readonly Label _readout = new();
    private readonly SampleStore _store;
    private readonly System.Windows.Forms.Timer _refreshTimer = new();
    private readonly List<(RoundedButton Button, TimeSpan Span)> _spanButtons = new();

    public GraphForm(SampleStore store)
    {
        _store = store;

        Text = "BatteryTrack";
        AutoScaleMode = AutoScaleMode.None;
        Width = 920;
        Height = 620;
        MinimumSize = new Size(640, 420);
        StartPosition = FormStartPosition.CenterScreen;
        BackColor = Theme.Background;
        ForeColor = Theme.Text;

        using var iconStream = typeof(GraphForm).Assembly.GetManifestResourceStream("BatteryTrack.Assets.app.ico");
        if (iconStream is not null) Icon = new Icon(iconStream);

        var headerPanel = new Panel
        {
            Dock = DockStyle.Top,
            Height = 72,
            BackColor = Theme.Panel,
            Padding = new Padding(12, 8, 12, 4)
        };

        _header.Dock = DockStyle.Top;
        _header.Height = 28;
        _header.Font = new Font(FontFamily.GenericSansSerif, 11f, FontStyle.Bold);
        _header.ForeColor = Theme.BatteryLine;

        _readout.Dock = DockStyle.Bottom;
        _readout.Height = 22;
        _readout.Font = new Font(FontFamily.GenericSansSerif, 9f);
        _readout.ForeColor = Theme.SubtleText;

        headerPanel.Controls.Add(_header);
        headerPanel.Controls.Add(_readout);

        var toolbar = new FlowLayoutPanel
        {
            Dock = DockStyle.Top,
            Height = 36,
            BackColor = Theme.Panel,
            Padding = new Padding(8, 4, 8, 4)
        };
        AddSpanButton(toolbar, "4 hours", TimeSpan.FromHours(4));
        AddSpanButton(toolbar, "12 hours", TimeSpan.FromHours(12));
        AddSpanButton(toolbar, "24 hours", TimeSpan.FromHours(24));
        AddSpanButton(toolbar, "7 days", TimeSpan.FromDays(7));

        _graph.Dock = DockStyle.Fill;
        _graph.MeasurementChanged += (_, measurement) => UpdateReadout(measurement);
        _graph.ViewSpanChanged += (_, _) => UpdateSpanButtons();

        Controls.Add(_graph);
        Controls.Add(toolbar);
        Controls.Add(headerPanel);

        VisibleChanged += (_, _) =>
        {
            if (Visible) _refreshTimer.Start();
            else _refreshTimer.Stop();
        };

        var initial = _store.Snapshot();
        _graph.SetData(initial, TimeSpan.FromHours(24));
        UpdateSpanButtons();
        UpdateHeader(initial);

        _refreshTimer.Interval = 5000;
        _refreshTimer.Tick += (_, _) => RefreshData();
        _refreshTimer.Start();
    }

    protected override void OnHandleCreated(EventArgs e)
    {
        base.OnHandleCreated(e);
        DarkTitleBar.Apply(Handle);
    }

    private void AddSpanButton(FlowLayoutPanel toolbar, string text, TimeSpan span)
    {
        var button = new RoundedButton
        {
            Text = text,
            AutoSize = true,
            Padding = new Padding(8, 3, 8, 3)
        };
        button.Click += (_, _) => _graph.SetViewSpan(span);
        toolbar.Controls.Add(button);
        _spanButtons.Add((button, span));
    }

    // The buttons are indicators as well as presets: a wheel zoom to a custom
    // scale leaves none highlighted, and clicking a preset restores the match.
    private void UpdateSpanButtons()
    {
        TimeSpan current = _graph.ViewSpan;
        const long tolerance = TimeSpan.TicksPerSecond;
        foreach (var (button, span) in _spanButtons)
            button.IsActive = Math.Abs(current.Ticks - span.Ticks) <= tolerance;
    }

    private void RefreshData()
    {
        var samples = _store.Snapshot();
        _graph.UpdateData(samples);
        UpdateHeader(samples);
    }

    private void UpdateHeader(BatterySample[] samples)
    {
        if (samples.Length == 0)
        {
            _header.Text = "Collecting battery data…";
            return;
        }

        var last = samples[^1];
        string state = last.Charging ? "charging" : last.AcOnline ? "plugged in" : "on battery";
        string temp = last.TemperatureC.HasValue ? $"  ·  {last.TemperatureC.Value:0.0}°C" : string.Empty;
        _header.ForeColor = last.AcOnline ? Theme.ChargingLine : Theme.BatteryLine;
        _header.Text = $"Current: {last.Percent}%  ({state}){temp}";
    }

    private void UpdateReadout(Measurement? measurement)
    {
        if (measurement is null)
        {
            _readout.Text = "Drag either vertical line (or the shaded area) to measure a period.";
            return;
        }

        string rate = measurement.RatePercentPerHour.ToString("+0.0;-0.0;0.0", CultureInfo.InvariantCulture);
        string eta = measurement.TimeToTarget.HasValue
            ? FormatDuration(measurement.TimeToTarget.Value)
            : "—";
        string direction = measurement.RatePercentPerHour < 0 ? "to empty" : "to full";

        _readout.Text =
            $"{measurement.Start.ToLocalTime():HH:mm:ss} → {measurement.End.ToLocalTime():HH:mm:ss}" +
            $"   ·   {measurement.StartSample.Percent}% → {measurement.EndSample.Percent}%" +
            $"   ·   {rate} %/h   ·   {eta} {direction}";
    }

    private static string FormatDuration(TimeSpan value)
    {
        if (value.TotalMinutes < 1) return $"{Math.Max(0, (int)value.TotalSeconds)}s";
        if (value.TotalHours < 1) return $"{(int)value.TotalMinutes} min";
        if (value.TotalDays < 1) return $"{(int)value.TotalHours} hrs {(int)value.Minutes} min";
        return $"{(int)value.TotalDays} days {(int)value.Hours} hrs";
    }
}
