// island-sensors – Sensor-Sidecar für island-core.
//
// Protokoll (eine JSON-Zeile pro Antwort auf stdout):
//   Start:            {"type":"ready","version":"…","admin":true}
//   stdin "sample" -> {"type":"sample","sensors":[{"hw":…,"hw_type":…,"name":…,"kind":…,"value":…}, …]}
//   stdin "quit" oder EOF -> Ende
// Alles andere (Logs, Fehler) geht nach stderr, damit stdout sauber bleibt.

using System.Security.Principal;
using System.Text.Json;
using System.Text.Json.Serialization;
using LibreHardwareMonitor.Hardware;

var stdout = new StreamWriter(Console.OpenStandardOutput()) { AutoFlush = true };
// Bibliotheken dürfen nicht auf stdout schreiben.
Console.SetOut(TextWriter.Null);

var computer = new Computer
{
    IsCpuEnabled = true,
    IsGpuEnabled = true,
    IsMotherboardEnabled = true,
    IsControllerEnabled = true,
    IsStorageEnabled = true,
    IsBatteryEnabled = true,
    IsPsuEnabled = true,
    IsMemoryEnabled = false,
    IsNetworkEnabled = false,
};

try
{
    computer.Open();
}
catch (Exception e)
{
    Console.Error.WriteLine($"Computer.Open failed: {e.Message}");
}

var json = new JsonSerializerOptions
{
    PropertyNamingPolicy = JsonNamingPolicy.SnakeCaseLower,
    DefaultIgnoreCondition = JsonIgnoreCondition.WhenWritingNull,
};
var updater = new UpdateVisitor();

bool admin;
using (var id = WindowsIdentity.GetCurrent())
    admin = new WindowsPrincipal(id).IsInRole(WindowsBuiltInRole.Administrator);

stdout.WriteLine(JsonSerializer.Serialize(new Ready("ready", typeof(Computer).Assembly.GetName().Version?.ToString() ?? "?", admin), json));

string? line;
while ((line = Console.ReadLine()) != null)
{
    line = line.Trim();
    if (line == "quit") break;
    if (line != "sample") continue;

    var sensors = new List<Reading>(256);
    try
    {
        computer.Accept(updater);
        foreach (var hw in computer.Hardware) Collect(hw, sensors);
    }
    catch (Exception e)
    {
        Console.Error.WriteLine($"Sample failed: {e.Message}");
    }
    stdout.WriteLine(JsonSerializer.Serialize(new Sample("sample", sensors), json));
}

computer.Close();
return 0;

static void Collect(IHardware hw, List<Reading> into)
{
    foreach (var s in hw.Sensors)
    {
        if (s.Value is float v && float.IsFinite(v))
            into.Add(new Reading(hw.Name, hw.HardwareType.ToString(), hw.Identifier.ToString(), s.Name, s.SensorType.ToString(), v));
    }
    foreach (var sub in hw.SubHardware) Collect(sub, into);
}

record Ready(string Type, string Version, bool Admin);
record Sample(string Type, List<Reading> Sensors);
record Reading(string Hw, string HwType, string HwId, string Name, string Kind, float Value);

sealed class UpdateVisitor : IVisitor
{
    public void VisitComputer(IComputer computer) => computer.Traverse(this);
    public void VisitHardware(IHardware hardware)
    {
        hardware.Update();
        foreach (var sub in hardware.SubHardware) sub.Accept(this);
    }
    public void VisitSensor(ISensor sensor) { }
    public void VisitParameter(IParameter parameter) { }
}
