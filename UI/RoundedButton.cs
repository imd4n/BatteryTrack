using System.Drawing;
using System.Drawing.Drawing2D;

namespace BatteryTrack.UI;

internal sealed class RoundedButton : Button
{
    private bool _hovered;
    private bool _pressed;
    private bool _active;

    public bool IsActive
    {
        get => _active;
        set
        {
            if (_active == value) return;
            _active = value;
            Invalidate();
        }
    }

    public RoundedButton()
    {
        SetStyle(
            ControlStyles.UserPaint |
            ControlStyles.AllPaintingInWmPaint |
            ControlStyles.OptimizedDoubleBuffer |
            ControlStyles.ResizeRedraw,
            true);
        FlatStyle = FlatStyle.Flat;
        FlatAppearance.BorderSize = 0;
        // Matches the toolbar so the area outside the rounded corners blends in.
        BackColor = Theme.Panel;
        ForeColor = Theme.Text;
    }

    protected override void OnPaint(PaintEventArgs e)
    {
        Graphics g = e.Graphics;
        g.SmoothingMode = SmoothingMode.AntiAlias;
        g.Clear(BackColor);

        var rect = new Rectangle(0, 0, Width - 1, Height - 1);
        using var path = Shapes.RoundedRect(rect, 6);

        Color face, border, fore;
        if (_active)
        {
            face = _pressed ? Color.FromArgb(52, 78, 88)
                : _hovered ? Color.FromArgb(44, 66, 74)
                : Color.FromArgb(36, 54, 60);
            border = Theme.BatteryLine;
            fore = Theme.BatteryLine;
        }
        else
        {
            face = _pressed ? Theme.Grid : _hovered ? Color.FromArgb(42, 42, 48) : Theme.Panel;
            border = Theme.Grid;
            fore = Theme.Text;
        }

        using var fill = new SolidBrush(face);
        using var borderPen = new Pen(border);
        g.FillPath(fill, path);
        g.DrawPath(borderPen, path);

        TextRenderer.DrawText(g, Text, Font, ClientRectangle, fore,
            TextFormatFlags.HorizontalCenter | TextFormatFlags.VerticalCenter | TextFormatFlags.NoPadding);
    }

    protected override void OnMouseEnter(EventArgs e)
    {
        base.OnMouseEnter(e);
        _hovered = true;
        Invalidate();
    }

    protected override void OnMouseLeave(EventArgs e)
    {
        base.OnMouseLeave(e);
        _hovered = false;
        _pressed = false;
        Invalidate();
    }

    protected override void OnMouseDown(MouseEventArgs e)
    {
        base.OnMouseDown(e);
        _pressed = true;
        Invalidate();
    }

    protected override void OnMouseUp(MouseEventArgs e)
    {
        base.OnMouseUp(e);
        _pressed = false;
        Invalidate();
    }
}
