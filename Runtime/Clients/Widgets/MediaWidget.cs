using System;
using Nox.CCK.Language;
using Nox.UI.Declarative;
using Nox.UI.Declarative.Layouts;
using Nox.UI.Widgets;
using UnityEngine;

namespace Nox.Media.Runtime.Clients {
	/// <summary>
	/// Tile of the media playing on the system: artwork, title, artist, transport and progress.
	/// The progress bar follows the service on its own, the rest re-renders when the session changes.
	/// </summary>
	public sealed class MediaWidget : IWidgetDocument {
		public static string GetDefaultPath()
			=> "media";

		public static IWidgetGenerator Generator()
			=> new WidgetGenerator(
				_ => Main.Service?.Current != null
					? new MediaWidget()
					: null
			);

		private IMediaService _service;
		private UiNode        _root;
		private Sprite        _equalizer;

		public string Path
			=> GetDefaultPath();

		public Vector2Int Size
			=> new(4, 2);

		public int Priority
			=> 95;

		public INode Root {
			get {
				Subscribe(Main.Service);

				if (_root != null && !_root.IsDirty)
					return _root;

				return _root = Build();
			}
		}

		public void OnEnable()
			=> Subscribe(Main.Service);

		public void OnDisable()
			=> Subscribe(null);

		public void OnDestroy()
			=> Subscribe(null);

		/// <summary>Follows the service even if it appears (or is replaced) after the widget was built.</summary>
		private void Subscribe(IMediaService service) {
			if (ReferenceEquals(_service, service))
				return;

			if (_service != null) {
				_service.SessionsUpdated.RemoveListener(Invalidate);
				_service.CurrentTrackChanged.RemoveListener(OnTrackChanged);
			}

			_service = service;

			if (_service == null)
				return;

			_service.SessionsUpdated.AddListener(Invalidate);
			_service.CurrentTrackChanged.AddListener(OnTrackChanged);
			Invalidate();
		}

		private void OnTrackChanged(MediaSession session)
			=> Invalidate();

		private void Invalidate() {
			if (_root != null)
				_root.IsDirty = true;
		}

		private MediaSession Current
			=> _service != null && _service.IsRunning
				? _service.Current
				: null;

		private MediaSession Playing {
			get {
				var session = Current;
				return session != null && session.Status != PlaybackStatus.Stopped
					? session
					: null;
			}
		}

		private UiNode Build() {
			var session = Playing;

			return Ui.Button(
				UiWidgetCard.Surface(),
				Cover(session),
				Ui.Element(
					"panel",
					Ui.Props(
						("width", "fill"),
						("height", "fill"),
						("background", new Color(0f, 0f, 0f, 0.35f)),
						("raycast", false)
					)
				),
				Body(session)
			);
		}

		private UiNode Cover(MediaSession session) {
			var texture = session == null ? null : _service?.GetThumbnail(session);

			if (texture == null)
				return null;

			return Ui.Element(
				"raw",
				Ui.Props(
					("width", "fill"),
					("height", "fill"),
					("fit", "cover"),
					("texture", texture),
					("raycast", false)
				)
			);
		}

		private UiNode Body(MediaSession session)
			=> Ui.Column(
				Ui.Props(
					("width", "fill"),
					("height", "fill"),
					("padding", "0,16,0,16"),
					("gap", "@dimen/gap"),
					("align", "middle-left")
				),
				Ui.Row(
					Ui.Props(
						("width", "fill"),
						("height", "auto"),
						("padding", "16,0,16,0"),
						("align", "middle-left")
					),
					Ui.Image(
						_equalizer ??= CreateEqualizer(),
						Ui.Props(
							("width", "@number/size-icon-sm"),
							("height", "@number/size-icon-sm"),
							("aspect", true),
							("color", "@color/text"),
							("raycast", false)
						)
					)
				),
				Ui.Element("spacer", Ui.Props()),
				Ui.Row(
					Ui.Props(
						("width", "fill"),
						("height", "auto"),
						("gap", "@dimen/gap"),
						("padding", "-16,0,16,0"),
						("align", "middle-left")
					),
					Ui.Column(
						Ui.Props(
							("style", UiLayout.ITEM_LABEL_STYLE),
							("width", "auto"),
							("height", "auto"),
							("gap", 0),
							("align", "middle-left"),
							("padding", "@dimen/edge-item")
						),
						Label(
							Title(session),
							UiLayout.BODY_STYLE,
							"@number/size-title"
						),
						Label(Subtitle(session), UiLayout.CAPTION_STYLE)
					),
					Ui.Element("spacer", Ui.Props()),
					Play(session)
				),
				Ui.Element("spacer", Ui.Props()),
				Ui.Row(
					Ui.Props(
						("width", "fill"),
						("height", "auto"),
						("padding", "16,0,16,0"),
						("gap", "@dimen/gap"),
						("align", "middle-center")
					),
					Skip(
						session,
						"ui:icons/left.png",
						session?.canPrevious ?? false,
						previous: true
					),
					Progress(session),
					Skip(
						session,
						"ui:icons/right.png",
						session?.canNext ?? false,
						previous: false
					)
				)
			);

		private static UiNode Label(Language value, string style, string size = null) {
			var props = Ui.Props(
				("style", style),
				("width", "auto"),
				("lines", 1),
				("overflow", "ellipsis"),
				("wrap", false),
				("valign", "geometry")
			);

			if (!string.IsNullOrEmpty(size))
				props["size"] = size;

			return Ui.Text(value, props);
		}

		private UiNode Play(MediaSession session) {
			var playing = session?.IsPlaying ?? false;
			var enabled = session != null && (playing ? session.canPause : session.canPlay);
			var icon    = Client.GetAsset<Sprite>(playing ? "ui:icons/pause.png" : "ui:icons/play_arrow.png");

			return IconButton(
				icon,
				UiLayout.ICON_BUTTON_STYLE,
				"@number/height-icon-button",
				enabled,
				() => _service?.TogglePlayPause(_service.Current?.id)
			);
		}

		private UiNode Skip(MediaSession session, string icon, bool enabled, bool previous)
			=> IconButton(
				Client.GetAsset<Sprite>(icon),
				UiLayout.GHOST_STYLE,
				"@number/height-control-sm",
				enabled,
				() => {
					if (previous)
						_service?.Previous(session?.id);
					else
						_service?.Next(session?.id);
				}
			);

		private static UiNode IconButton(Sprite icon, string style, string size, bool enabled, Action onPress)
			=> Ui.Button(
				Ui.Props(
					("style", style),
					("background", "@color/surface"),
					("hover", "@color/surface-hover"),
					("pressed", "@color/surface-pressed"),
					("width", size),
					("height", size),
					("padding", 0),
					("disabled", !enabled),
					("onPress", onPress)
				),
				Ui.Image(
					icon,
					Ui.Props(
						("width", "@number/size-icon-sm"),
						("height", "@number/size-icon-sm"),
						("aspect", true),
						("raycast", false)
					)
				)
			);

		private UiNode Progress(MediaSession session) {
			var duration = session?.durationMs ?? 0;
			var seekable = session != null && session.canSeek && duration > 0;

			return Ui.Element(
				"slider",
				Ui.Props(
					("width", "fill"),
					("height", "@number/height-control-sm"),
					("track-height", 3f),
					("fill", "@color/text"),
					("handle-dot", 12f),
					("handle", "@color/text"),
					("disabled", !seekable),
					("min", 0f),
					("max", (float)Math.Max(duration, 1)),
					("value", (Func<float>)(() => Position)),
					("onChanged", (Action<float>)(value => _service?.SeekMs((long)value, _service.Current?.id)))
				)
			);
		}

		private float Position {
			get {
				var session = Current;

				if (_service == null || session == null || session.durationMs <= 0)
					return 0f;

				return Mathf.Clamp(_service.GetPositionMs(session), 0f, session.durationMs);
			}
		}

		private static Language Title(MediaSession session)
			=> session == null
				? new Language("media.widget.empty")
				: string.IsNullOrEmpty(session.title)
					? new Language("media.widget.untitled")
					: Language.Literal(session.title);

		private static Language Subtitle(MediaSession session)
			=> session == null
				? default
				: string.IsNullOrEmpty(session.artist)
					? Language.Literal(session.appName)
					: Language.Literal(session.artist);
		private static Sprite CreateEqualizer() {
			const int size     = 32;
			const int barWidth = 4;
			const int gap      = 2;
			var heights = new[] { 12, 24, 17, 27 };

			var texture = new Texture2D(size, size, TextureFormat.RGBA32, false) {
				filterMode = FilterMode.Bilinear,
				wrapMode   = TextureWrapMode.Clamp
			};

			var pixels = new Color[size * size];
			var clear  = new Color(1f, 1f, 1f, 0f);

			for (var i = 0; i < pixels.Length; i++)
				pixels[i] = clear;

			var total  = heights.Length * barWidth + (heights.Length - 1) * gap;
			var startX = (size - total) / 2;

			for (var bar = 0; bar < heights.Length; bar++) {
				var x0 = startX + bar * (barWidth + gap);
				var y0 = (size - heights[bar]) / 2;

				for (var y = y0; y < y0 + heights[bar]; y++)
					for (var x = x0; x < x0 + barWidth; x++)
						pixels[y * size + x] = Color.white;
			}

			texture.SetPixels(pixels);
			texture.Apply();

			var sprite = Sprite.Create(texture, new Rect(0f, 0f, size, size), new Vector2(0.5f, 0.5f), 100f);
			sprite.name = "media-equalizer";
			return sprite;
		}
	}
}



