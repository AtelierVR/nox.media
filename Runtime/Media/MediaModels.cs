using System;

namespace Nox.Media.Runtime {
	public enum PlaybackStatus { Unknown, Playing, Paused, Stopped, Changing }

	/// <summary>Codes partagés avec la lib Rust (unity_media_command).</summary>
	public enum MediaCommand { Play = 0, Pause = 1, Toggle = 2, Stop = 3, Next = 4, Previous = 5, Seek = 6 }

	/// <summary>
	/// Désérialisé par JsonUtility : les champs publics en camelCase correspondent au JSON de la lib native.
	/// </summary>
	[Serializable]
	public class MediaSession {
		public string id;
		public string appName;
		public string title;
		public string artist;
		public string album;
		public string status;
		public long   positionMs;
		public long   durationMs;
		public string artUrl;
		public bool   hasThumbnail;
		public int    thumbnailRev;
		public bool   canPlay;
		public bool   canPause;
		public bool   canNext;
		public bool   canPrevious;
		public bool   canSeek;
		public bool   isCurrent;

		public PlaybackStatus Status
			=> Enum.TryParse(status, true, out PlaybackStatus s) ? s : PlaybackStatus.Unknown;

		public bool IsPlaying
			=> Status == PlaybackStatus.Playing;
	}

	[Serializable]
	public class MediaSnapshot {
		public MediaSession[] sessions = new MediaSession[0];
		public long           timestampMs;
		public string         error;
	}
}
