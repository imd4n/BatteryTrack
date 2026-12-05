using System.Drawing;
using System.Drawing.Drawing2D;
using System.Drawing.Text;
using System.Globalization;
using BatteryTrack.Collection;

namespace BatteryTrack.UI;

internal sealed class GraphView : Control
{
    private const int LeftMargin = 58;
    private const int RightMargin = 64;
    private const int TopMargin = 30;
    private const int BottomMargin = 82;
    private const long MinWindowTicks = TimeSpan.TicksPerSecond * 30;
    private const long MinViewSpanTicks = TimeSpan.TicksPerMinute;
    private const double ZoomStep = 1.25;
    private static readonly TimeSpan MaxGap = TimeSpan.FromMinutes(5);

    private readonly MeasureOverlay _overlay = new();
    private BatterySample[] _samples = Array.Empty<BatterySample>();
    private DateTimeOffset _viewStart;
    private DateTimeOffset _viewEnd;
    private MeasureOverlay.DragTarget _drag;
    private long _dragAnchorTicks;

    public event EventHandler<Measurement?>? MeasurementChanged;
    public event EventHandler<TimeSpan>? ViewSpanChanged;

    public TimeSpan ViewSpan => _viewEnd - _viewStart;

    public GraphView()
    {
        SetStyle(
            ControlStyles.AllPaintingInWmPaint |
            ControlStyles.UserPaint |
            ControlStyles.DoubleBuffer |
            ControlStyles.ResizeRedraw,
            true);
        BackColor = Theme.Background;
        MouseDown += OnMouseDown;
        MouseMove += OnMouseMove;
        MouseUp += OnMouseUp;
        MouseWheel += OnMouseWheel;
    }

    public void SetData(BatterySample[] samples, TimeSpan viewSpan)
    {
        _samples = samples ?? Array.Empty<BatterySample>();
        if (_samples.Length > 0)
        {
            DateTimeOffset max = _samples[^1].Timestamp;
            DateTimeOffset min = _samples[0].Timestamp;
            _viewEnd = max;
            _viewStart = max - viewSpan;
            if (_viewStart < min) _viewStart = min;
            _overlay.SetSamples(_samples);
            _overlay.Clamp(_viewStart, _viewEnd);
        }
        RaiseMeasurement();
        NotifyViewSpan();
        Invalidate();
    }

    public void UpdateData(BatterySample[] samples)
    {
        _samples = samples ?? Array.Empty<BatterySample>();
        if (_samples.Length > 0)
        {
            DateTimeOffset max = _samples[^1].Timestamp;
            DateTimeOffset min = _samples[0].Timestamp;
            TimeSpan delta = max - _viewEnd;
            if (delta > TimeSpan.Zero)
            {
                _viewEnd = max;
                _viewStart += delta;
            }
            if (_viewStart < min) _viewStart = min;
            _overlay.SetSamples(_samples);
            _overlay.Clamp(_viewStart, _viewEnd);
        }
        RaiseMeasurement();
        NotifyViewSpan();
        Invalidate();
    }

    public void SetViewSpan(TimeSpan span)
    {
        if (_samples.Length == 0) return;
        _viewEnd = _samples[^1].Timestamp;
        _viewStart = _viewEnd - span;
        DateTimeOffset min = _samples[0].Timestamp;
        if (_viewStart < min) _viewStart = min;
        _overlay.Clamp(_viewStart, _viewEnd);
        RaiseMeasurement();
        NotifyViewSpan();
        Invalidate();
    }

    private void RaiseMeasurement() => MeasurementChanged?.Invoke(this, _overlay.Compute());
    private void NotifyViewSpan() => ViewSpanChanged?.Invoke(this, ViewSpan);

    private int PlotWidth => Math.Max(1, ClientSize.Width - LeftMargin - RightMargin);
    private int PlotHeight => Math.Max(1, ClientSize.Height - TopMargin - BottomMargin);

    private int TimeToX(DateTimeOffset time)
    {
        long span = (_viewEnd - _viewStart).Ticks;
        if (span <= 0) return LeftMargin;
        double ratio = (time - _viewStart).Ticks / (double)span;
        return LeftMargin + (int)Math.Round(ratio * PlotWidth);
    }

    private DateTimeOffset XToTime(int x)
    {
        long span = (_viewEnd - _viewStart).Ticks;
        double ratio = (x - LeftMargin) / (double)PlotWidth;
        ratio = Math.Clamp(ratio, 0, 1);
        return _viewStart.AddTicks((long)(span * ratio));
    }

    private int PercentY(int percent)
        => TopMargin + PlotHeight - (int)Math.Round(percent / 100.0 * PlotHeight);

    private int TempToY(double temp, double min, double max)
    {
        double ratio = (temp - min) / (max - min);
        ratio = Math.Clamp(ratio, 0, 1);
        return TopMargin + PlotHeight - (int)Math.Round(ratio * PlotHeight);
    }

    protected override void OnPaint(PaintEventArgs e)
    {
        base.OnPaint(e);
        Graphics g = e.Graphics;
        g.Clear(Theme.Background);
        g.SmoothingMode = SmoothingMode.AntiAlias;
        g.TextRenderingHint = TextRenderingHint.ClearTypeGridFit;

        var visible = _samples
            .Where(s => s.Timestamp >= _viewStart && s.Timestamp <= _viewEnd)
            .ToArray();

        double[] temps = visible
            .Where(s => s.TemperatureC.HasValue)
            .Select(s => s.TemperatureC!.Value)
            .ToArray();

        bool hasTemp = temps.Length > 0;
        double tMin = 20, tMax = 40;
        if (hasTemp)
        {
            tMin = temps.Min();
            tMax = temps.Max();
            if (tMax - tMin < 10)
            {
                double mid = (tMin + tMax) / 2;
                tMin = mid - 5;
                tMax = mid + 5;
            }
            tMin -= 2;
            tMax += 2;
        }

        DrawGrid(g, tMin, tMax, hasTemp);

        if (_samples.Length == 0)
        {
            using var font = new Font(FontFamily.GenericSansSerif, 10f);
            using var brush = new SolidBrush(Theme.SubtleText);
            g.DrawString("No samples yet — collecting every 30 seconds…", font, brush, LeftMargin + 12, TopMargin + 20);
            return;
        }

        if (visible.Length == 0) return;

        DrawSelection(g);
        DrawBattery(g, visible);
        if (hasTemp)
            DrawTemperature(g, visible.Where(s => s.TemperatureC.HasValue).ToArray(), tMin, tMax);
        DrawMarkers(g, visible);
    }

    private void DrawGrid(Graphics g, double tMin, double tMax, bool hasTemp)
    {
        using var gridPen = new Pen(Theme.Grid);
        using var axisPen = new Pen(Theme.SubtleText);
        using var font = new Font(FontFamily.GenericSansSerif, 9f);
        using var brush = new SolidBrush(Theme.SubtleText);

        for (int p = 0; p <= 100; p += 20)
        {
            int y = PercentY(p);
            g.DrawLine(gridPen, LeftMargin, y, LeftMargin + PlotWidth, y);
            g.DrawString($"{p}%", font, brush, 6, y - font.Height / 2f);
        }

        g.DrawLine(axisPen, LeftMargin, TopMargin, LeftMargin, TopMargin + PlotHeight);
        g.DrawLine(axisPen, LeftMargin + PlotWidth, TopMargin, LeftMargin + PlotWidth, TopMargin + PlotHeight);
        g.DrawLine(axisPen, LeftMargin, TopMargin + PlotHeight, LeftMargin + PlotWidth, TopMargin + PlotHeight);

        const int ticks = 6;
        long spanTicks = (_viewEnd - _viewStart).Ticks;
        for (int i = 0; i <= ticks; i++)
        {
            DateTimeOffset time = _viewStart.AddTicks(spanTicks * i / ticks);
            int x = TimeToX(time);
            g.DrawLine(gridPen, x, TopMargin, x, TopMargin + PlotHeight);

            DateTime local = time.ToLocalTime().DateTime;
            string timeLabel = local.ToString("HH:mm", CultureInfo.InvariantCulture);
            SizeF size = g.MeasureString(timeLabel, font);
            g.DrawString(timeLabel, font, brush, x - size.Width / 2, TopMargin + PlotHeight + 5);

            if (i == 0 || i == ticks)
            {
                string dateLabel = local.ToString("dd.MM", CultureInfo.InvariantCulture);
                SizeF dateSize = g.MeasureString(dateLabel, font);
                g.DrawString(dateLabel, font, brush, x - dateSize.Width / 2, TopMargin + PlotHeight + 20);
            }
        }

        if (hasTemp)
        {
            for (int i = 0; i <= 5; i++)
            {
                double value = tMin + (tMax - tMin) * i / 5.0;
                int y = TempToY(value, tMin, tMax);
                g.DrawString($"{value:0}°C", font, brush, LeftMargin + PlotWidth + 6, y - font.Height / 2f);
            }
            g.DrawString("Temp", font, brush, LeftMargin + PlotWidth + 6, TopMargin + 28);
        }
    }

    private void DrawSelection(Graphics g)
    {
        int leftX = TimeToX(_overlay.LeftTime);
        int rightX = TimeToX(_overlay.RightTime);
        using var brush = new SolidBrush(Theme.SelectionFill);
        g.FillRectangle(brush, leftX, TopMargin, Math.Max(1, rightX - leftX), PlotHeight);
    }

    private void DrawBattery(Graphics g, BatterySample[] visible)
    {
        foreach (var segment in SplitSegments(visible, splitByPower: true))
        {
            if (segment.Count < 2) continue;

            bool onPower = segment[^1].AcOnline;
            using var fill = new SolidBrush(onPower ? Theme.ChargingFill : Theme.BatteryFill);
            using var pen = new Pen(onPower ? Theme.ChargingLine : Theme.BatteryLine, 2f);

            var points = segment
                .Select(s => new PointF(TimeToX(s.Timestamp), PercentY(s.Percent)))
                .ToArray();

            var polygon = new List<PointF>(points.Length + 2)
            {
                new(points[0].X, TopMargin + PlotHeight)
            };
            polygon.AddRange(points);
            polygon.Add(new PointF(points[^1].X, TopMargin + PlotHeight));

            g.FillPolygon(fill, polygon.ToArray());
            g.DrawLines(pen, points);
        }
    }

    private void DrawTemperature(Graphics g, BatterySample[] samples, double min, double max)
    {
        using var pen = new Pen(Theme.TempLine, 1.6f);
        foreach (var segment in SplitSegments(samples))
        {
            if (segment.Count < 2) continue;
            var points = segment
                .Select(s => new PointF(TimeToX(s.Timestamp), TempToY(s.TemperatureC!.Value, min, max)))
                .ToArray();
            g.DrawLines(pen, points);
        }
    }

    private void DrawMarkers(Graphics g, BatterySample[] visible)
    {
        int leftX = TimeToX(_overlay.LeftTime);
        int rightX = TimeToX(_overlay.RightTime);

        using var linePen = new Pen(Theme.Marker, 1.5f);
        g.DrawLine(linePen, leftX, TopMargin, leftX, TopMargin + PlotHeight);
        g.DrawLine(linePen, rightX, TopMargin, rightX, TopMargin + PlotHeight);

        using var dotBrush = new SolidBrush(Theme.Marker);
        using var font = new Font(FontFamily.GenericSansSerif, 9f);

        var left = Nearest(visible, _overlay.LeftTime);
        var right = Nearest(visible, _overlay.RightTime);

        Rectangle leftBox = Rectangle.Empty;
        Rectangle rightBox = Rectangle.Empty;

        if (left is not null)
        {
            int y = PercentY(left.Percent);
            g.FillEllipse(dotBrush, leftX - 5, y - 5, 10, 10);
            leftBox = PercentLabelBox(g, leftX, y, $"{left.Percent}%", font);
        }
        if (right is not null)
        {
            int y = PercentY(right.Percent);
            g.FillEllipse(dotBrush, rightX - 5, y - 5, 10, 10);
            rightBox = PercentLabelBox(g, rightX, y, $"{right.Percent}%", font);
        }

        // When the markers are close together the labels land on the same spot;
        // stack the right one below (or above) the left instead of overlapping.
        if (leftBox.IntersectsWith(rightBox))
        {
            rightBox.Y = leftBox.Bottom + 4;
            if (rightBox.Bottom > TopMargin + PlotHeight - 2)
                rightBox.Y = leftBox.Y - rightBox.Height - 4;
        }

        if (left is not null) DrawBox(g, leftBox, $"{left.Percent}%", font);
        if (right is not null) DrawBox(g, rightBox, $"{right.Percent}%", font);

        var measurement = _overlay.Compute();
        if (measurement is not null)
        {
            string rate = measurement.RatePercentPerHour.ToString("+0.0;-0.0;0.0", CultureInfo.InvariantCulture) + " %/h";
            var rateBox = MeasureBox(g, (leftX + rightX) / 2, TopMargin + 16, rate, font);
            if (rateBox.IntersectsWith(leftBox) || rateBox.IntersectsWith(rightBox))
            {
                int below = Math.Max(leftBox.Bottom, rightBox.Bottom) + 4;
                rateBox.Y = Math.Min(below, TopMargin + PlotHeight - 2 - rateBox.Height);
            }
            DrawBox(g, rateBox, rate, font, Theme.MarkerFill, Theme.Marker);
        }

        DateTime leftLocal = _overlay.LeftTime.ToLocalTime().DateTime;
        DateTime rightLocal = _overlay.RightTime.ToLocalTime().DateTime;
        string leftTimeText = leftLocal.ToString("HH:mm:ss", CultureInfo.InvariantCulture);
        string rightTimeText = rightLocal.ToString("HH:mm:ss", CultureInfo.InvariantCulture);

        string leftDateText = leftLocal.ToString("dd.MM.yy", CultureInfo.InvariantCulture);
        string rightDateText = rightLocal.ToString("dd.MM.yy", CultureInfo.InvariantCulture);

        DrawBottomPair(g, leftX, rightX, leftTimeText, rightTimeText, font, TopMargin + PlotHeight + 46, Theme.Text);
        DrawBottomPair(g, leftX, rightX, leftDateText, rightDateText, font, TopMargin + PlotHeight + 68, Theme.SubtleText);
    }

    private void DrawBottomPair(
        Graphics g,
        int leftX,
        int rightX,
        string leftText,
        string rightText,
        Font font,
        int y,
        Color foreground)
    {
        int leftWidth = (int)Math.Ceiling(g.MeasureString(leftText, font).Width) + 12;
        int rightWidth = (int)Math.Ceiling(g.MeasureString(rightText, font).Width) + 12;
        int minCenter = LeftMargin + Math.Max(leftWidth, rightWidth) / 2;
        int maxCenter = LeftMargin + PlotWidth - Math.Max(leftWidth, rightWidth) / 2;
        int separation = leftWidth / 2 + rightWidth / 2 + 6;

        int leftCenter = Math.Clamp(leftX, minCenter, maxCenter);
        int rightCenter = Math.Clamp(rightX, minCenter, maxCenter);
        if (rightCenter - leftCenter < separation)
        {
            rightCenter = leftCenter + separation;
            if (rightCenter > maxCenter)
            {
                rightCenter = maxCenter;
                leftCenter = rightCenter - separation;
            }
            if (leftCenter < minCenter) leftCenter = minCenter;
        }

        DrawBox(g, MeasureBox(g, leftCenter, y, leftText, font), leftText, font, Theme.Panel, foreground);
        DrawBox(g, MeasureBox(g, rightCenter, y, rightText, font), rightText, font, Theme.Panel, foreground);
    }

    private Rectangle PercentLabelBox(Graphics g, int markerX, int dotY, string text, Font font)
    {
        // Prefer above the dot; near the top edge flip below so the box stays
        // inside the plot and the dot remains visible.
        var rect = MeasureBox(g, markerX, dotY - 17, text, font);
        if (rect.Y < TopMargin + 2)
            rect = MeasureBox(g, markerX, dotY + 17, text, font);

        int minY = TopMargin + 2;
        int maxY = Math.Max(minY, TopMargin + PlotHeight - 2 - rect.Height);
        rect.Y = Math.Clamp(rect.Y, minY, maxY);
        return rect;
    }

    private Rectangle MeasureBox(Graphics g, int centerX, int centerY, string text, Font font)
    {
        SizeF size = g.MeasureString(text, font);
        int width = (int)Math.Ceiling(size.Width) + 12;
        int height = (int)Math.Ceiling(size.Height) + 6;

        int minX = LeftMargin + width / 2;
        int maxX = LeftMargin + PlotWidth - width / 2;
        if (maxX < minX)
        {
            minX = maxX = LeftMargin + PlotWidth / 2;
        }
        int x = Math.Clamp(centerX, minX, maxX);
        return new Rectangle(x - width / 2, centerY - height / 2, width, height);
    }

    private static void DrawBox(
        Graphics g,
        Rectangle rect,
        string text,
        Font font,
        Color? background = null,
        Color? foreground = null)
    {
        Color back = background ?? Theme.Panel;
        Color fore = foreground ?? Theme.Text;

        using var path = Shapes.RoundedRect(rect, 5);
        using var fill = new SolidBrush(back);
        using var border = new Pen(fore);
        using var textBrush = new SolidBrush(fore);
        using var format = new StringFormat
        {
            Alignment = StringAlignment.Center,
            LineAlignment = StringAlignment.Center,
            FormatFlags = StringFormatFlags.NoWrap
        };
        g.FillPath(fill, path);
        g.DrawPath(border, path);
        g.DrawString(text, font, textBrush, rect, format);
    }

    private static BatterySample? Nearest(BatterySample[] samples, DateTimeOffset target)
        => samples.MinBy(s => Math.Abs((s.Timestamp - target).Ticks));

    private static List<List<BatterySample>> SplitSegments(BatterySample[] samples, bool splitByPower = false)
    {
        var result = new List<List<BatterySample>>();
        List<BatterySample>? current = null;
        foreach (var sample in samples)
        {
            if (current is null || sample.Timestamp - current[^1].Timestamp > MaxGap)
            {
                current = new List<BatterySample>();
                result.Add(current);
            }
            else if (splitByPower && sample.AcOnline != current[^1].AcOnline)
            {
                // Carry the boundary sample into the new segment so the line stays
                // continuous across a power-state change.
                current = new List<BatterySample> { current[^1] };
                result.Add(current);
            }
            current.Add(sample);
        }
        return result;
    }

    private void OnMouseWheel(object? sender, MouseEventArgs e)
    {
        if (_samples.Length < 2) return;

        long spanTicks = ViewSpan.Ticks;
        if (spanTicks <= 0) return;

        // Keep the time under the cursor pinned while the window grows/shrinks.
        DateTimeOffset anchor = XToTime(e.X);
        double ratio = (anchor - _viewStart).Ticks / (double)spanTicks;
        ratio = Math.Clamp(ratio, 0, 1);

        DateTimeOffset min = _samples[0].Timestamp;
        DateTimeOffset max = _samples[^1].Timestamp;
        long maxTicks = (max - min).Ticks;
        long minTicks = Math.Min(MinViewSpanTicks, maxTicks);
        double factor = e.Delta > 0 ? 1.0 / ZoomStep : ZoomStep;
        long ticks = (long)Math.Clamp(spanTicks * factor, minTicks, maxTicks);
        if (ticks == spanTicks) return;

        DateTimeOffset newStart = anchor.AddTicks(-(long)Math.Round(ticks * ratio));
        DateTimeOffset newEnd = newStart.AddTicks(ticks);
        if (newStart < min)
        {
            newStart = min;
            newEnd = newStart.AddTicks(ticks);
        }
        if (newEnd > max)
        {
            newEnd = max;
            newStart = newEnd.AddTicks(-ticks);
        }

        _viewStart = newStart;
        _viewEnd = newEnd;
        _overlay.Clamp(_viewStart, _viewEnd);
        RaiseMeasurement();
        NotifyViewSpan();
        Invalidate();
    }

    private void OnMouseDown(object? sender, MouseEventArgs e)
    {
        if (_samples.Length == 0) return;
        int leftX = TimeToX(_overlay.LeftTime);
        int rightX = TimeToX(_overlay.RightTime);
        _drag = _overlay.HitTest(e.X, leftX, rightX);
        if (_drag == MeasureOverlay.DragTarget.None) return;
        if (_drag == MeasureOverlay.DragTarget.Region)
            _dragAnchorTicks = (XToTime(e.X) - _overlay.LeftTime).Ticks;
        Capture = true;
    }

    private void OnMouseMove(object? sender, MouseEventArgs e)
    {
        if (_drag == MeasureOverlay.DragTarget.None) return;
        DateTimeOffset time = XToTime(e.X);

        switch (_drag)
        {
            case MeasureOverlay.DragTarget.Left:
                if (time < _viewStart) time = _viewStart;
                if (time.Ticks > _overlay.RightTime.Ticks - MinWindowTicks)
                    time = _overlay.RightTime.AddTicks(-MinWindowTicks);
                _overlay.LeftTime = time;
                break;

            case MeasureOverlay.DragTarget.Right:
                if (time > _viewEnd) time = _viewEnd;
                if (time.Ticks < _overlay.LeftTime.Ticks + MinWindowTicks)
                    time = _overlay.LeftTime.AddTicks(MinWindowTicks);
                _overlay.RightTime = time;
                break;

            case MeasureOverlay.DragTarget.Region:
                long width = (_overlay.RightTime - _overlay.LeftTime).Ticks;
                long newLeft = time.Ticks - _dragAnchorTicks;
                if (newLeft < _viewStart.Ticks) newLeft = _viewStart.Ticks;
                if (newLeft + width > _viewEnd.Ticks) newLeft = _viewEnd.Ticks - width;
                _overlay.LeftTime = _viewStart.AddTicks(newLeft - _viewStart.Ticks);
                _overlay.RightTime = _overlay.LeftTime.AddTicks(width);
                break;
        }

        RaiseMeasurement();
        Invalidate();
    }

    private void OnMouseUp(object? sender, MouseEventArgs e)
    {
        _drag = MeasureOverlay.DragTarget.None;
        Capture = false;
    }
}
