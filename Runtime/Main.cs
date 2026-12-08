using System;
using Nox.CCK.Language;
using Nox.CCK.Mods.Cores;
using Nox.CCK.Mods.Initializers;
using Logger = Nox.CCK.Utils.Logger;

namespace Nox.Media.Runtime {
	public class Main : IMainModInitializer {
		private const string LIB_NAME = "unity_media";

		private IModCoreAPI _coreAPI;
		private MediaService _service;
		private LanguagePack _lang;

		private MediaSession _lastTrack;

		public static IMediaService Service { get; private set; }

		public void OnInitialize(IModCoreAPI api) {
			_coreAPI = api;

			_lang = _coreAPI.AssetAPI.GetAsset<LanguagePack>("lang.asset");
			LanguageManager.AddPack(_lang);

			try {
				api.LibAPI.Load(LIB_NAME);

				var native = MediaNative.Bind(api.LibAPI, LIB_NAME);
				_service = new MediaService(native);

				_service.CurrentTrackChanged.AddListener(OnCurrentTrackChanged);
				_service.SessionsUpdated.AddListener(OnFirstSessionsUpdated);

				if (!_service.Start())
					throw new InvalidOperationException("unity_media_start a échoué");

				Service = _service;
				Info($"Lecture des médias démarrée (lib native v{_service.NativeVersion}).");
			} catch (Exception e) {
				Logger.LogError(new Exception($"Impossible d'initialiser la lib média", e), tag: nameof(Main));
				Cleanup();
			}
		}

		public void OnUpdate()
			=> _service?.Tick();

		public void OnDispose() {
			Cleanup();
			_coreAPI = null;
		}

		private void Cleanup() {
			Service = null;
			_lastTrack = null;

			LanguageManager.RemovePack(_lang);
			_lang = null;

			_service?.Dispose();
			_service = null;

			try {
				_coreAPI?.LibAPI.Unload(LIB_NAME);
			} catch (Exception e) {
				Logger.LogError(new Exception($"Échec du déchargement de la lib média", e), tag: nameof(Main));
			}
		}

		private void OnFirstSessionsUpdated() {
			_service.SessionsUpdated.RemoveListener(OnFirstSessionsUpdated);
			if (_service.Current == null)
				Info("Aucun média en cours au démarrage.");
		}

		private void OnCurrentTrackChanged(MediaSession current) {
			var previous = _lastTrack;

			Client.Widget?.Changed.Invoke();

			if (current == null) {
				Info(previous != null
					? $"Média terminé : {Describe(previous)}. Plus aucun média en cours."
					: "Plus aucun média en cours.");
				_lastTrack = null;
				return;
			}

			if (current.Status == PlaybackStatus.Stopped) {
				Info($"Média terminé : {Describe(current)}");
				_lastTrack = null;
				return;
			}

			Info(previous != null
				? $"Média changé : {Describe(previous)} → {Describe(current)}"
				: $"Média en cours : {Describe(current)}");
			_lastTrack = current;
		}

		private static string Describe(MediaSession s) {
			var artist = string.IsNullOrEmpty(s.artist) ? "?" : s.artist;
			var title  = string.IsNullOrEmpty(s.title) ? "(sans titre)" : s.title;
			var album  = string.IsNullOrEmpty(s.album) ? string.Empty : $" [{s.album}]";
			return $"{artist} - {title}{album} ({s.appName}, {s.Status})";
		}

		private static void Info(string message)
			=> Logger.Log(message, tag: nameof(Main));
	}
}
