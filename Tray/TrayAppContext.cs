using System.Drawing;
using System.Windows.Forms;
using BatteryTrack.Collection;
using BatteryTrack.UI;
using Microsoft.Win32;

namespace BatteryTrack.Tray;

internal sealed class TrayAppContext : ApplicationContext
{
    private const string RunKey = @"Software\Microsoft\Windows\CurrentVersion\Run";
    private const string AppName = "BatteryTrack";

    private readonly NotifyIcon _tray;
    private readonly SampleStore _store;
    private readonly Control _invoker;
    private readonly Icon[] _icons = new Icon[11];
    private GraphForm? _graph;
    private bool _exiting;

    public TrayAppContext(SampleStore store, SamplerWorker sampler, Control invoker)
    {
        _store = store;
        _invoker = invoker;
        sampler.SampleTaken += OnSample;

        for (int i = 0; i < _icons.Length; i++)
            _icons[i] = MakeBatteryIcon(i * 10);

        var menu = new ContextMenuStrip();
        menu.Items.Add("Open graph", null, (_, _) => ShowGraph());
        menu.Items.Add(new ToolStripSeparator());

        var startupItem = new ToolStripMenuItem("Start with Windows")
        {
            Checked = IsStartupEnabled()
        };
        startupItem.Click += (_, _) =>
        {
            SetStartupEnabled(!startupItem.Checked);
            startupItem.Checked = IsStartupEnabled();
        };
        menu.Items.Add(startupItem);
        menu.Items.Add(new ToolStripSeparator());
        menu.Items.Add("Exit", null, (_, _) => ExitApp());

        _tray = new NotifyIcon
        {
            Icon = _icons[10],
            Text = "BatteryTrack — collecting…",
            Visible = true,
            ContextMenuStrip = menu
        };
        _tray.DoubleClick += (_, _) => ShowGraph();

        UpdateTrayText(store.Latest());
    }

    public void ShowGraph()
    {
        if (_graph is null || _graph.IsDisposed)
        {
            _graph = new GraphForm(_store);
            _graph.FormClosing += (_, e) =>
            {
                if (!_exiting)
                {
                    e.Cancel = true;
                    _graph.Hide();
                }
            };
        }

        if (!_graph.Visible) _graph.Show();
        _graph.BringToFront();
    }

    private void OnSample(object? sender, BatterySample sample)
    {
        _invoker.BeginInvoke(new Action(() => UpdateTrayText(sample)));
    }

    private void UpdateTrayText(BatterySample? sample)
    {
        if (sample is null)
        {
            _tray.Text = "BatteryTrack — collecting…";
            return;
        }

        string temp = sample.TemperatureC.HasValue ? $" · {sample.TemperatureC.Value:0.0}°C" : string.Empty;
        string state = sample.Charging ? "charging" : sample.AcOnline ? "plugged" : "discharging";
        _tray.Text = $"BatteryTrack: {sample.Percent}%{temp} ({state})";

        int index = Math.Clamp(sample.Percent / 10, 0, _icons.Length - 1);
        _tray.Icon = _icons[index];
    }

    private void ExitApp()
    {
        _exiting = true;
        _graph?.Close();
        _graph?.Dispose();
        _tray.Visible = false;
        _tray.Dispose();
        foreach (var icon in _icons) icon.Dispose();
        ExitThread();
    }

    private static Icon MakeBatteryIcon(int percent)
    {
        using var bitmap = new Bitmap(32, 32);
        using (var g = Graphics.FromImage(bitmap))
        {
            g.Clear(Color.Transparent);
            using var outline = new Pen(Color.White, 2f);
            g.DrawRectangle(outline, 3, 9, 22, 14);
            g.FillRectangle(Brushes.White, 26, 13, 3, 6);

            int fillWidth = (int)Math.Round(20 * percent / 100.0);
            Color color = percent <= 20
                ? Color.FromArgb(255, 90, 80)
                : percent <= 50
                    ? Color.FromArgb(255, 190, 70)
                    : Color.FromArgb(90, 210, 120);
            using var brush = new SolidBrush(color);
            if (fillWidth > 0)
                g.FillRectangle(brush, 5, 11, fillWidth, 10);
        }
        return Icon.FromHandle(bitmap.GetHicon());
    }

    private static bool IsStartupEnabled()
    {
        try
        {
            using var key = Registry.CurrentUser.OpenSubKey(RunKey);
            return !string.IsNullOrEmpty(key?.GetValue(AppName) as string);
        }
        catch
        {
            return false;
        }
    }

    private static void SetStartupEnabled(bool enabled)
    {
        try
        {
            using var key = Registry.CurrentUser.OpenSubKey(RunKey, writable: true);
            if (key is null) return;
            if (enabled)
                key.SetValue(AppName, $"\"{Application.ExecutablePath}\"");
            else
                key.DeleteValue(AppName, false);
        }
        catch
        {
            // Registry access may be restricted; ignore.
        }
    }
}
