using System.Buffers.Binary;
using System.Text;
using System.Text.Json;
using KikitanTranslator.Capture;
using KikitanTranslator.Recognizers;
using KikitanTranslator.Utility;

Console.OutputEncoding = new UTF8Encoding(false);
if (args is ["--self-test"])
{
    var fixture = new byte[1280];
    BinaryPrimitives.WriteInt16LittleEndian(fixture, 16384);
    var mock = new PipeCapture(() => {});
    mock.Start();
    using var mockInput = new MemoryStream(fixture);
    var good = false;
    mock.OnDataReceived += (samples, _) => good = samples.Length == 640 && samples[0] == 0.5f;
    await mock.Read(mockInput);
    return good ? 0 : 1;
}
if (args.Length != 1 || args[0] is not ("zh-CN" or "ja-JP" or "en-US"))
    return 2;

var outputLock = new object();
void Emit(string kind, string? text = null)
{
    lock (outputLock)
    {
        Console.WriteLine(JsonSerializer.Serialize(new { kind, text }));
        Console.Out.Flush();
    }
}

var capture = new PipeCapture(() => Emit("capture"));
var recognizer = new Bing(capture);
recognizer.OnRecognizerStatusChanged += status => Emit(status switch
{
    RecognizerStatus.Running => "ready",
    RecognizerStatus.Connecting => "connecting",
    _ => "disconnected"
});
recognizer.OnRecognitionReceived += (text, final) =>
{
    if (!string.IsNullOrWhiteSpace(text))
        Emit(final ? "final" : "partial", text.Length > 4000 ? text[..4000] : text);
};

try
{
    recognizer.Start(args[0], new ErrorSink(() => Emit("error")));
    using var input = Console.OpenStandardInput();
    await capture.Read(input);
    return 0;
}
catch
{
    Emit("error");
    return 1;
}

sealed class ErrorSink(Action notify) : IErrorHandler
{
    public void OnError(string message) => notify();
}

sealed class PipeCapture(Action onStart) : ICapture
{
    private volatile bool active;

    public event OnData? OnDataReceived;
    public uint GetSampleRate() => 16000;
    public bool Start()
    {
        active = true;
        onStart();
        return true;
    }
    public void Stop() => active = false;
    public void Pause() => active = false;
    public void Resume() => active = true;

    public async Task Read(Stream input)
    {
        var pcm = new byte[1280];
        while (true)
        {
            try
            {
                await input.ReadExactlyAsync(pcm);
            }
            catch (EndOfStreamException)
            {
                return;
            }

            if (!active)
                continue;
            var samples = new float[pcm.Length / 2];
            for (var i = 0; i < samples.Length; i++)
                samples[i] = BinaryPrimitives.ReadInt16LittleEndian(pcm.AsSpan(i * 2, 2)) / 32768f;
            OnDataReceived?.Invoke(samples, true);
        }
    }
}