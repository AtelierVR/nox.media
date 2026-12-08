using System.Collections.Generic;
using UnityEngine;
using UnityEngine.Events;

namespace Nox.Media.Runtime {
	/// <summary>
	/// Accès aux médias en cours de lecture sur le système. Toutes les méthodes sont à appeler
	/// depuis le thread principal. Un <c>sessionId</c> null désigne la session courante.
	/// </summary>
	public interface IMediaService {
		/// <summary>Erreur remontée par le backend natif (ex. plateforme non supportée), sinon vide.</summary>
		string Error { get; }

		/// <summary>Vrai une fois le thread natif démarré.</summary>
		bool IsRunning { get; }

		IReadOnlyList<MediaSession> Sessions { get; }

		/// <summary>Session courante (celle qui joue, sinon la première), ou null.</summary>
		MediaSession Current { get; }

		/// <summary>Déclenché après chaque lecture d'un nouveau snapshot.</summary>
		UnityEvent SessionsUpdated { get; }

		/// <summary>
		/// Déclenché quand la session courante change de piste ou d'application, disparaît
		/// (l'argument vaut alors null) ou passe à l'état Stopped (l'argument est la session arrêtée).
		/// </summary>
		UnityEvent<MediaSession> CurrentTrackChanged { get; }

		/// <summary>Position en ms, interpolée entre deux snapshots pour une barre de progression fluide.</summary>
		long GetPositionMs(MediaSession session);

		/// <summary>
		/// Miniature en cache (rechargée seulement si l'image change). Le service détruit la texture :
		/// ne la détruisez pas vous-même. Linux (http) et macOS : utiliser <c>artUrl</c>.
		/// </summary>
		Texture2D GetThumbnail(MediaSession session);

		bool Play(string sessionId = null);
		bool Pause(string sessionId = null);
		bool TogglePlayPause(string sessionId = null);
		bool Stop(string sessionId = null);
		bool Next(string sessionId = null);
		bool Previous(string sessionId = null);
		bool SeekMs(long positionMs, string sessionId = null);
	}
}
