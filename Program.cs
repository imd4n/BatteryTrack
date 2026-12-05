using System.Windows.Forms;
using BatteryTrack.Collection;
using BatteryTrack.Tray;

namespace BatteryTrack;

internal static class Program
{
    private const string MutexName = @"Local\BatteryTrack.SingleInstance";
    private const string ShowEventName = @"Local\BatteryTrack.ShowGraph";

    [STAThread]
    private static void Main()
    {
        // PerMonitorV2 keeps the custom-painted chart and the form in the same pixel space.
        Application.SetHighDpiMode(HighDpiMode.PerMonitorV2);
        Application.EnableVisualStyles();
        Application.SetCompatibleTextRenderingDefault(false);

        // Single instance: a second launch just asks the first one to show its graph.
        using var mutex = new Mutex(true, MutexName, out bool createdNew);
        if (!createdNew)
        {
            try
            {
                using var existing = EventWaitHandle.OpenExisting(ShowEventName);
                existing.Set();
            }
            catch (WaitHandleCannotBeOpenedException)
            {
                // The other instance is shutting down; nothing to do.
            }
            return;
        }

        // Hidden control used to marshal calls from the sampler/signal threads to the UI thread.
        using var invoker = new Control();
        invoker.CreateControl();

        using var showEvent = new EventWaitHandle(false, EventResetMode.AutoReset, ShowEventName);
        var store = new SampleStore();
        var reader = new BatteryReader();
        var sampler = new SamplerWorker(reader, store);
        var context = new TrayAppContext(store, sampler, invoker);

        bool running = true;
        var signalThread = new Thread(() =>
        {
            while (running)
            {
                showEvent.WaitOne();
                if (!running) break;
                try
                {
                    invoker.BeginInvoke(new Action(context.ShowGraph));
                }
                catch (ObjectDisposedException)
                {
                    break;
                }
            }
        })
        {
            IsBackground = true
        };
        signalThread.Start();

        sampler.Start();
        Application.Run(context);

        running = false;
        showEvent.Set();
        signalThread.Join(1000);
        sampler.Stop();
        reader.Dispose();
    }
}
