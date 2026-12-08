using System;
using Nox.CCK.Mods.Cores;
using Nox.CCK.Mods.Initializers;
using Nox.CCK.Utils;
using Nox.Media.Runtime.Clients;
using Nox.UI;
using Nox.UI.Widgets;

namespace Nox.Media.Runtime {
	public class Client : IClientModInitializer {
		internal static IUiAPI UiAPI
			=> Instance?.CoreAPI?.ModAPI.GetMod("ui")?.GetInstance<IUiAPI>();

		public static T GetAsset<T>(ResourceIdentifier path) where T : UnityEngine.Object
			=> Instance.CoreAPI.AssetAPI.GetAsset<T>(path);

		internal static Client Instance;
		internal IClientModCoreAPI CoreAPI;

		private uint[] _documents = Array.Empty<uint>();

		internal static IWidgetGenerator Widget;

		public void OnInitializeClient(IClientModCoreAPI api) {
			Instance = this;
			CoreAPI = api;

			var documents = UiAPI?.Documents;

			if (documents != null) {
				Widget = MediaWidget.Generator();
				_documents = new[] { documents.Register(Widget) };
			}
		}

		public void OnDisposeClient() {
			foreach (var document in _documents)
				UiAPI?.Documents?.Unregister(document);

			_documents = Array.Empty<uint>();
			Widget = null;

			CoreAPI = null;
			Instance = null;
		}
	}
}
