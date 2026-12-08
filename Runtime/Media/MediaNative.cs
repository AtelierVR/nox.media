using System;
using System.Runtime.InteropServices;
using Nox.CCK.Mods.Libs;

namespace Nox.Media.Runtime {
	/// <summary>
	/// Liaison avec la lib native sans DllImport : les exports sont résolus par
	/// <see cref="ILibAPI.GetDelegate{T}"/> après <see cref="ILibAPI.Load"/>.
	/// </summary>
	internal sealed class MediaNative {
		[UnmanagedFunctionPointer(CallingConvention.Cdecl)]
		internal delegate int StartFn(uint pollIntervalMs);

		[UnmanagedFunctionPointer(CallingConvention.Cdecl)]
		internal delegate int VersionFn();

		[UnmanagedFunctionPointer(CallingConvention.Cdecl)]
		internal delegate void StopFn();

		[UnmanagedFunctionPointer(CallingConvention.Cdecl)]
		internal delegate IntPtr GetSnapshotFn();

		[UnmanagedFunctionPointer(CallingConvention.Cdecl)]
		internal delegate void FreeStringFn(IntPtr s);

		[UnmanagedFunctionPointer(CallingConvention.Cdecl)]
		internal delegate IntPtr GetThumbnailFn([MarshalAs(UnmanagedType.LPUTF8Str)] string sessionId, out int len);

		[UnmanagedFunctionPointer(CallingConvention.Cdecl)]
		internal delegate void FreeBytesFn(IntPtr p, int len);

		[UnmanagedFunctionPointer(CallingConvention.Cdecl)]
		internal delegate int CommandFn([MarshalAs(UnmanagedType.LPUTF8Str)] string sessionId, int command, long arg);

		// Les delegates sont conservés dans des champs : ils ne sont donc pas collectés tant que la liaison vit.
		private VersionFn     _version;
		private StartFn       _start;
		private StopFn        _stop;
		private GetSnapshotFn _getSnapshot;
		private FreeStringFn  _freeString;
		private GetThumbnailFn _getThumbnail;
		private FreeBytesFn   _freeBytes;
		private CommandFn     _command;

		private MediaNative() { }

		/// <summary>La lib doit déjà avoir été chargée par ce mod (<c>lib.Load(libName)</c>).</summary>
		public static MediaNative Bind(ILibAPI lib, string libName)
			=> new MediaNative {
				_version      = lib.GetDelegate<VersionFn>(libName, "unity_media_version"),
				_start        = lib.GetDelegate<StartFn>(libName, "unity_media_start"),
				_stop         = lib.GetDelegate<StopFn>(libName, "unity_media_stop"),
				_getSnapshot  = lib.GetDelegate<GetSnapshotFn>(libName, "unity_media_get_snapshot"),
				_freeString   = lib.GetDelegate<FreeStringFn>(libName, "unity_media_free_string"),
				_getThumbnail = lib.GetDelegate<GetThumbnailFn>(libName, "unity_media_get_thumbnail"),
				_freeBytes    = lib.GetDelegate<FreeBytesFn>(libName, "unity_media_free_bytes"),
				_command      = lib.GetDelegate<CommandFn>(libName, "unity_media_command"),
			};

		/// <summary>0 = démarré, 1 = déjà démarré : les deux sont un succès.</summary>
		public bool Start(int pollIntervalMs)
			=> _start((uint)Math.Max(100, pollIntervalMs)) >= 0;

		/// <summary>Version de l'ABI native chargée.</summary>
		public int Version
			=> _version();

		public void Stop()
			=> _stop();

		public string GetSnapshotJson() {
			var p = _getSnapshot();
			if (p == IntPtr.Zero) return null;
			try { return Marshal.PtrToStringUTF8(p); }
			finally { _freeString(p); }
		}

		public byte[] GetThumbnail(string sessionId) {
			if (string.IsNullOrEmpty(sessionId)) return null;
			var p = _getThumbnail(sessionId, out var len);
			if (p == IntPtr.Zero || len <= 0) return null;
			try {
				var bytes = new byte[len];
				Marshal.Copy(p, bytes, 0, len);
				return bytes;
			} finally {
				_freeBytes(p, len);
			}
		}

		public bool SendCommand(string sessionId, MediaCommand command, long arg = 0)
			=> _command(sessionId ?? string.Empty, (int)command, arg) == 0;
	}
}
