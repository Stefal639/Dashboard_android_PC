// Programma finto per le prove. Se si chiama Inventor.exe espone gli stessi
// oggetti COM di Autodesk Inventor che DashboardPC usa; con qualsiasi altro nome
// scrive nel titolo i tasti ricevuti.
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Windows.Forms;

[assembly: ComVisible(true)]

public class Named { public string InternalName { get; set; } }
public class PlanarSketch { }
public class PartDocument {
    public int DocumentType { get { return 12290; } }
    public string SubType { get { return "{4D29B490-49B2-11D0-93C3-7E0706000000}"; } }
}
public class SoftwareVersion { public string DisplayVersion { get { return "2026 (prova)"; } } }

public class ControlDefinition {
    internal Action Run;
    public string InternalName { get; set; }
    public string DisplayName { get; set; }
    public bool Enabled { get { return true; } }
    public void Execute2(bool synchronous) {
        if (synchronous) throw new InvalidOperationException("doveva essere asincrono");
        Run();
    }
}

public class ControlDefinitions {
    readonly List<ControlDefinition> all = new List<ControlDefinition>();
    internal void Add(string id, string name, Action run) {
        all.Add(new ControlDefinition { InternalName = id, DisplayName = name, Run = run });
    }
    public int Count { get { return all.Count; } }
    public ControlDefinition Item(object key) {
        var found = key is int ? all[(int)key - 1] : all.Find(c => c.InternalName == (string)key);
        if (found == null) throw new ArgumentException("comando inesistente");
        return found;
    }
}

public class CommandManager {
    public CommandManager() { ControlDefinitions = new ControlDefinitions(); }
    public ControlDefinitions ControlDefinitions { get; private set; }
}
public class Camera {
    readonly Form form;
    internal Camera(Form form) { this.form = form; }
    public int ViewOrientationType { get; set; }
    public void Fit() { ViewOrientationType = -1; }
    public void Apply() { form.Text = "VISTA " + ViewOrientationType; }
}
public class View { public Camera Camera { get; internal set; } }
public class UserInterfaceManager { public Named ActiveEnvironment { get; internal set; } }

public class FakeInventor {
    readonly PartDocument document = new PartDocument();
    bool sketching;
    public FakeInventor(Form form) {
        CommandManager = new CommandManager();
        UserInterfaceManager = new UserInterfaceManager();
        SoftwareVersion = new SoftwareVersion();
        ActiveView = new View { Camera = new Camera(form) };
        var commands = CommandManager.ControlDefinitions;
        commands.Add("PartNewSketchCmd", "Avvia schizzo 2D", () => SetSketch(true));
        // Nome diverso da quello previsto: va trovato comunque.
        commands.Add("PartxExtrudeCmd", "Estrusione", () => form.Text = "ESTRUSIONE");
        commands.Add("SketchLineCmd", "Linea", () => form.Text = "LINEA");
        commands.Add("FinishSketchCmd", "Termina schizzo", () => SetSketch(false));
        SetSketch(false);
    }
    void SetSketch(bool value) {
        sketching = value;
        var name = value ? "PMxPartSketchEnvironment" : "PMxPartEnvironment";
        UserInterfaceManager.ActiveEnvironment = new Named { InternalName = name };
    }
    public CommandManager CommandManager { get; private set; }
    public View ActiveView { get; private set; }
    public UserInterfaceManager UserInterfaceManager { get; private set; }
    public SoftwareVersion SoftwareVersion { get; private set; }
    public object ActiveEditObject { get { return sketching ? (object)new PlanarSketch() : document; } }
    public object ActiveEditDocument { get { return document; } }
    public object ActiveDocument { get { return document; } }
}

static class Program {
    [DllImport("oleaut32.dll", PreserveSig = false)]
    static extern void RegisterActiveObject([MarshalAs(UnmanagedType.IUnknown)] object o, ref Guid clsid, uint flags, out uint id);

    [STAThread]
    static void Main() {
        var name = System.IO.Path.GetFileNameWithoutExtension(Application.ExecutablePath);
        var form = new Form { Text = name, KeyPreview = true };
        object inventor = null;
        if (name == "Inventor") {
            inventor = new FakeInventor(form);
            var clsid = Type.GetTypeFromProgID("Inventor.Application", true).GUID;
            uint id;
            RegisterActiveObject(inventor, ref clsid, 0, out id);
        } else {
            form.KeyDown += (s, e) => form.Text = "TASTI " + e.KeyData;
        }
        Application.Run(form);
        GC.KeepAlive(inventor);
    }
}
