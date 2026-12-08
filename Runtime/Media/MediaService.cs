using System;
using System.Collections.Generic;
using System.IO;
using System.Threading;
using Newtonsoft.Json;
using Nox.CCK.Utils;
using UnityEngine;
using UnityEngine.Events;

namespace Nox.Media.Runtime {
	/// <summary>
	/// Service sans MonoBehaviour : <see cref="Tick"/> est appelé à chaque frame par le mod (Main.OnUpdate).
	/// Les appels natifs sont non bloquants (lecture d'un snapshot en cache côté Rust).
	/// </summary>
	public sealed class MediaService : IMediaService, IDisposable {
		private sealed class ThumbCache {
			public int       Rev;
			public Texture2D Tex;
		}

		private readonly MediaNative _native;
		private readonly int         _nativePollIntervalMs;
		private readonly float       _refreshInterval;

		private readonly Dictionary<string, ThumbCache> _thumbs = new Dictionary<string, ThumbCache>();
		private MediaSnapshot _snapshot = new MediaSnapshot();
		private MediaSession  _current;
		private bool   _running;
		private float  _nextRefresh;
		private string _currentKey    = string.Empty;
		private string _lastError     = string.Empty;
		private long   _lastTimestamp = -1;
		private string _polledJson;
		private int    _parsing;
		private MediaSnapshot _parsed;
		private bool   _inline;

		[ThreadStatic] private static JsonSerializer _serializer;

		public UnityEvent SessionsUpdated { get; } = new UnityEvent();
		public UnityEvent<MediaSession> CurrentTrackChanged { get; } = new UnityEvent<MediaSession>();

		/// <param name="nativePollIntervalMs">Fréquence d'interrogation de l'OS par le thread natif.</param>
		/// <param name="refreshInterval">Fréquence (s) de lecture du snapshot côté Unity.</param>
		internal MediaService(MediaNative native, int nativePollIntervalMs = 500, float refreshInterval = 0.25f) {
			_native               = native;
			_nativePollIntervalMs = nativePollIntervalMs;
			_refreshInterval      = Mathf.Max(0.05f, refreshInterval);
		}

		public string Error
			=> _snapshot.error ?? string.Empty;

		public bool IsRunning
			=> _running;

		internal int NativeVersion
			=> _native.Version;

		public IReadOnlyList<MediaSession> Sessions
			=> _snapshot.sessions;

		public MediaSession Current
			=> _current;

		internal bool Start() {
			if (_running) return true;
			_running = _native.Start(_nativePollIntervalMs);
			return _running;
		}

		/// <summary>À appeler à chaque frame depuis le thread principal.</summary>
		internal void Tick() {
			if (!_running) return;

			var parsed = Interlocked.Exchange(ref _parsed, null);

			if (parsed != null)
				Apply(parsed);

			if (Time.unscaledTime < _nextRefresh) return;
			_nextRefresh = Time.unscaledTime + _refreshInterval;
			Refresh();
		}

		private void Refresh() {
			var json = _native.GetSnapshotJson();
			if (string.IsNullOrEmpty(json)) return;

			if (json == _polledJson) return;

			if (_inline) {
				Apply(Parse(json, inline: true));
				return;
			}

			if (Interlocked.CompareExchange(ref _parsing, 1, 0) != 0) return;

			_polledJson = json;

			ThreadPool.UnsafeQueueUserWorkItem(_ => {
				try {
					var snapshot = Parse(json, inline: false);

					if (snapshot != null)
						Interlocked.Exchange(ref _parsed, snapshot);
				} finally {
					Volatile.Write(ref _parsing, 0);
				}
			}, null);
		}

		private MediaSnapshot Parse(string json, bool inline) {
			MediaSnapshot snapshot;

			try {
				if (inline) {
					snapshot = JsonUtility.FromJson<MediaSnapshot>(json);
				} else {
					var serializer = _serializer ??= JsonSerializer.CreateDefault();

					using var reader = new JsonTextReader(new StringReader(json));
					snapshot = serializer.Deserialize<MediaSnapshot>(reader);
				}
			} catch (Exception exception) {
				if (!inline) {
					_inline = true;
					Debug.LogWarning("[Media] Falling back to the main thread parser: " + exception.Message);
				} else {
					Debug.LogWarning("[Media] JSON invalide : " + exception.Message);
				}

				return null;
			}

			if (snapshot == null)
				return null;
			snapshot.sessions ??= Array.Empty<MediaSession>();

			return snapshot;
		}

		private void Apply(MediaSnapshot snap) {
			if (snap == null) return;

			var moved = snap.timestampMs != _lastTimestamp;

			_snapshot = snap;
			_current  = null;
			foreach (var session in snap.sessions)
				if (session.isCurrent) {
					_current = session;
					break;
				}

			if (!moved) return;

			_lastTimestamp = snap.timestampMs;

			var error = snap.error ?? string.Empty;
			if (error != _lastError) {
				_lastError = error;
				if (error.Length > 0) Debug.LogWarning("[Media] " + error);
			}

			PruneThumbnails();

			var key = _current == null
				? string.Empty
				: _current.id + "|" + _current.title + "|" + _current.artist + "|" + _current.album
				  + "|" + (_current.Status == PlaybackStatus.Stopped);
			if (key != _currentKey) {
				_currentKey = key;
				CurrentTrackChanged.Invoke(_current);
			}

			SessionsUpdated.Invoke();
		}

		public long GetPositionMs(MediaSession session) {
			if (session == null) return 0;

			var pos = session.positionMs;

			if (session.IsPlaying && _lastTimestamp > 0) {
				var elapsed = DateTimeOffset.UtcNow.ToUnixTimeMilliseconds() - _lastTimestamp;
				if (elapsed > 0)
					pos += elapsed;
			}

			if (session.durationMs > 0 && pos > session.durationMs)
				pos = session.durationMs;

			return Math.Max(0, pos);
		}

		public Texture2D GetThumbnail(MediaSession session) {
			if (!_running || session == null || string.IsNullOrEmpty(session.id)) return null;

			_thumbs.TryGetValue(session.id, out var cache);

			if (!session.hasThumbnail) {
				if (cache != null) {
					if (cache.Tex != null) cache.Tex.Destroy();
					_thumbs.Remove(session.id);
				}
				return null;
			}

			if (cache != null && cache.Rev == session.thumbnailRev && cache.Tex != null)
				return cache.Tex;

			var bytes = _native.GetThumbnail(session.id);
			if (bytes == null || bytes.Length == 0) return cache?.Tex;

			var tex = new Texture2D(2, 2, TextureFormat.RGBA32, false);
			if (!tex.LoadImage(bytes)) {
				tex.Destroy();
				return cache?.Tex;
			}

			if (cache != null && cache.Tex != null) cache.Tex.Destroy();
			_thumbs[session.id] = new ThumbCache { Rev = session.thumbnailRev, Tex = tex };
			return tex;
		}

		private void PruneThumbnails() {
			if (_thumbs.Count == 0) return;

			var alive = new HashSet<string>();
			foreach (var s in _snapshot.sessions) alive.Add(s.id);

			var dead = new List<string>();
			foreach (var kv in _thumbs)
				if (!alive.Contains(kv.Key)) dead.Add(kv.Key);

			foreach (var id in dead) {
				if (_thumbs[id].Tex != null) _thumbs[id].Tex.Destroy();
				_thumbs.Remove(id);
			}
		}

		// ── Commandes : sessionId == null → session courante ──

		public bool Play(string sessionId = null)             => Send(MediaCommand.Play, sessionId);
		public bool Pause(string sessionId = null)            => Send(MediaCommand.Pause, sessionId);
		public bool TogglePlayPause(string sessionId = null)  => Send(MediaCommand.Toggle, sessionId);
		public bool Stop(string sessionId = null)             => Send(MediaCommand.Stop, sessionId);
		public bool Next(string sessionId = null)             => Send(MediaCommand.Next, sessionId);
		public bool Previous(string sessionId = null)         => Send(MediaCommand.Previous, sessionId);
		public bool SeekMs(long positionMs, string sessionId = null)
			=> Send(MediaCommand.Seek, sessionId, positionMs);

		private bool Send(MediaCommand command, string sessionId, long arg = 0)
			=> _running && _native.SendCommand(sessionId, command, arg);

		/// <summary>Arrête le thread natif et détruit les textures. À appeler avant de décharger la lib.</summary>
		public void Dispose() {
			if (_running) {
				_running = false;
				_native.Stop();
			}
			foreach (var c in _thumbs.Values)
				if (c.Tex != null) c.Tex.Destroy();
			_thumbs.Clear();
			_current = null;
			_lastTimestamp = -1;

			SessionsUpdated.RemoveAllListeners();
			CurrentTrackChanged.RemoveAllListeners();
		}
	}
}
