using System;
using System.ComponentModel;
using System.IO;
using System.Runtime.InteropServices;

// Menyalin semua resource dari berkas .res (keluaran rc.exe) ke sebuah .exe.
public static class Resources
{
    [DllImport("kernel32", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern IntPtr BeginUpdateResource(string file, bool deleteExisting);
    [DllImport("kernel32", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern bool UpdateResource(IntPtr update, IntPtr type, IntPtr name, ushort language, byte[] data, uint size);
    [DllImport("kernel32", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern bool EndUpdateResource(IntPtr update, bool discard);

    public static void Apply(string exe, string res)
    {
        var update = BeginUpdateResource(exe, false);
        if (update == IntPtr.Zero) throw new Win32Exception();
        using (var r = new BinaryReader(File.OpenRead(res)))
        {
            while (r.BaseStream.Position < r.BaseStream.Length)
            {
                var start = r.BaseStream.Position;
                uint size = r.ReadUInt32(), header = r.ReadUInt32();
                IntPtr type = Id(r), name = Id(r);
                r.BaseStream.Position = start + header - 10; // bahasa, versi, ciri
                var language = r.ReadUInt16();
                r.BaseStream.Position = start + header;
                var data = r.ReadBytes((int)size);
                r.BaseStream.Position = (r.BaseStream.Position + 3) & ~3L;
                if (size > 0 && !UpdateResource(update, type, name, language, data, size)) throw new Win32Exception();
            }
        }
        if (!EndUpdateResource(update, false)) throw new Win32Exception();
    }

    static IntPtr Id(BinaryReader r)
    {
        if (r.ReadUInt16() != 0xFFFF) throw new InvalidDataException("nama resource harus berupa angka");
        return (IntPtr)r.ReadUInt16();
    }
}
