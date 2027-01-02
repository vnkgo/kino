#!/usr/bin/env node
import http from "node:http";
import fs from "node:fs";
import path from "node:path";
import { URL } from "node:url";
import { FIXTURES_DIR, ensureFixtures } from "./generate-fixtures.mjs";

const TICKS_PER_SEC = 10_000_000;

export const MOCK_USER = {
  username: "tester",
  password: "mock-pass",
  userId: "user-tester-01",
};

export const MOCK_TOKENS = {
  serverA: "mock-token-uhd-cinema-001",
  serverB: "mock-token-anime-hub-002",
};

export const MOCK_OPENSUBTITLES = {
  apiKey: "mock-os-api-key-001",
};

export const MOCK_WEBDAV = {
  username: "davuser",
  password: "mock-dav-password",
  basePath: "/dav",
};

export const MOCK_TRAKT = {
  clientId: "mock-trakt-client-id",
  clientSecret: "mock-trakt-client-secret",
  accessToken: "mock-trakt-access-token-001",
  refreshToken: "mock-trakt-refresh-token-001",
  username: "nerv_pilot",
};

function createServerADataset(minLibs = 0) {
  const views = [
    {
      Id: "lib-a-movies",
      Name: "4K 蓝光电影",
      Type: "CollectionFolder",
      CollectionType: "movies",
      PrimaryImageAspectRatio: 16 / 9,
      ImageTags: { Primary: "tag-lib-movies" },
      _imageFile: "lib_movies.png",
    },
    {
      Id: "lib-a-boxsets",
      Name: "精选合集",
      Type: "CollectionFolder",
      CollectionType: "boxsets",
      PrimaryImageAspectRatio: 16 / 9,
      ImageTags: { Primary: "tag-lib-boxset" },
      _imageFile: "lib_boxset.png",
    },
  ];
  const extraLibSeeds = [
    ["lib-a-uhd-remux", "UHD 原盘 Remux", "movies"],
    ["lib-a-dovi", "杜比视界影院", "movies"],
    ["lib-a-imax", "IMAX Enhanced", "movies"],
    ["lib-a-sci-fi", "科幻巨制", "movies"],
    ["lib-a-action", "动作大片", "movies"],
    ["lib-a-cn", "华语经典", "movies"],
    ["lib-a-hk", "港产片库", "movies"],
    ["lib-a-jp-film", "日本映画", "movies"],
    ["lib-a-eu-film", "欧洲艺术电影", "movies"],
    ["lib-a-us-tv", "美剧典藏", "tvshows"],
    ["lib-a-uk-tv", "英剧精选", "tvshows"],
    ["lib-a-doc", "4K 纪录片", "tvshows"],
    ["lib-a-concert", "演唱会现场", "movies"],
    ["lib-a-anime-mov", "剧场版动画", "movies"],
    ["lib-a-4k-hdr", "HDR10+ 专库", "movies"],
    ["lib-a-family", "合家欢动画", "movies"],
    ["lib-a-mystery", "悬疑犯罪", "movies"],
    ["lib-a-classic", "黑白经典", "movies"],
  ];
  for (let i = 0; views.length < minLibs; i++) {
    const seed = extraLibSeeds[i];
    const id = seed ? seed[0] : `lib-a-extra-${i + 1}`;
    const name = seed ? seed[1] : `扩展媒体库 ${i + 1}`;
    const ctype = seed ? seed[2] : (i % 2 === 0 ? "movies" : "tvshows");
    views.push({
      Id: id,
      Name: name,
      Type: "CollectionFolder",
      CollectionType: ctype,
      PrimaryImageAspectRatio: 16 / 9,
      ImageTags: { Primary: `tag-${id}` },
      _imageFile: i % 2 === 0 ? "lib_movies.png" : "lib_boxset.png",
    });
  }

  const people = {
    "person-a-dir": {
      Id: "person-a-dir",
      Name: "丹尼斯·维伦纽瓦",
      Type: "Person",
      Role: "Director",
      Overview: "Mock 导演资料：以宏大科幻视觉美学与 4K IMAX 构图著称。",
      PrimaryImageTag: "tag-person-dir",
      ImageTags: { Primary: "tag-person-dir" },
      PrimaryImageAspectRatio: 1,
      _imageFile: "person_director.png",
    },
    "person-a-va": {
      Id: "person-a-va",
      Name: "瑞恩·高斯林",
      Type: "Person",
      Role: "Actor",
      Overview: "Mock 演员资料：主演《银翼杀手 2049》4K 典藏版。",
      PrimaryImageTag: "tag-person-va",
      ImageTags: { Primary: "tag-person-va" },
      PrimaryImageAspectRatio: 1,
      _imageFile: "person_va.png",
    },
    "person-a-va2": {
      Id: "person-a-va2",
      Name: "哈里森·福特",
      Type: "Person",
      Role: "Actor",
      Overview: "Mock 演员资料：饰演瑞克·戴克。",
      PrimaryImageTag: "tag-person-a-va2",
      ImageTags: { Primary: "tag-person-a-va2" },
      PrimaryImageAspectRatio: 1,
      _imageFile: "person_va.png",
    },
    "person-a-va3": {
      Id: "person-a-va3",
      Name: "安娜·德·阿玛斯",
      Type: "Person",
      Role: "Actor",
      Overview: "Mock 演员资料：饰演乔伊。",
      PrimaryImageTag: "tag-person-a-va3",
      ImageTags: { Primary: "tag-person-a-va3" },
      PrimaryImageAspectRatio: 1,
      _imageFile: "person_va.png",
    },
  };

  const items = [
    {
      Id: "mov-a-4k-01",
      Name: "银翼杀手 2049：4K 典藏版",
      OriginalTitle: "Blade Runner 2049 (Mock UHD)",
      Type: "Movie",
      ParentId: "lib-a-movies",
      ProductionYear: 2017,
      PremiereDate: "2017-10-06T00:00:00.0000000Z",
      ProviderIds: {
        Tmdb: "335984",
        Imdb: "tt1856101",
      },
      CommunityRating: 8.5,
      CriticRating: 88,
      OfficialRating: "R",
      Overview: "用于 NERV-Cinema 4K HDR10 多版本切换、HTTP 302 直链剥离认证头及章节跳过测试的模拟影片。",
      Taglines: ["More human than human."],
      Genres: ["科幻", "动作"],
      Studios: [{ Id: "studio-a-1", Name: "Alcon Mock" }],
      People: [
        { Id: "person-a-dir", Name: "丹尼斯·维伦纽瓦", Role: "导演", Type: "Director", PrimaryImageTag: "tag-person-dir" },
        { Id: "person-a-va", Name: "瑞恩·高斯林", Role: "K", Type: "Actor", PrimaryImageTag: "tag-person-va" },
        { Id: "person-a-va2", Name: "哈里森·福特", Role: "瑞克·戴克", Type: "Actor", PrimaryImageTag: "tag-person-a-va2" },
        { Id: "person-a-va3", Name: "安娜·德·阿玛斯", Role: "乔伊", Type: "Actor", PrimaryImageTag: "tag-person-a-va3" },
      ],
      RunTimeTicks: 12 * TICKS_PER_SEC,
      PrimaryImageAspectRatio: 2 / 3,
      ImageTags: { Primary: "tag-mov-a-01", Logo: "tag-logo-bladerunner" },
      BackdropImageTags: ["tag-bd-mov-a-01"],
      _logoFile: "logo_bladerunner.png",
      UserData: {
        PlaybackPositionTicks: 2 * TICKS_PER_SEC,
        PlayCount: 0,
        IsFavorite: true,
        Played: false,
        PlayedPercentage: 16.7,
        LastPlayedDate: "2026-12-27T18:30:00.0000000Z",
      },
      Chapters: [
        { StartPositionTicks: 0, Name: "Intro" },
        { StartPositionTicks: 3 * TICKS_PER_SEC, Name: "Main" },
        { StartPositionTicks: 9 * TICKS_PER_SEC, Name: "Outro" },
      ],
      MediaSources: [
        {
          Id: "ms-a-4k-hdr",
          Name: "4K HDR10 Remux (HEVC 2160p)",
          Path: "/media/movies/Blade.Runner.2049.2017.2160p.UHD.BluRay.REMUX.HEVC.mkv",
          Container: "mkv",
          Size: 48_000_000_000,
          Bitrate: 58_000_000,
          RunTimeTicks: 12 * TICKS_PER_SEC,
          DirectStreamUrl: "/emby/Videos/mov-a-4k-01/stream.mkv?Static=true&MediaSourceId=ms-a-4k-hdr",
          Trickplay: {
            "320": {
              Width: 320,
              Height: 180,
              TileWidth: 2,
              TileHeight: 2,
              ThumbnailCount: 12,
              Interval: 1000,
              Bandwidth: 0,
            },
          },
          MediaStreams: [
            {
              Index: 0,
              Type: "Video",
              Codec: "hevc",
              Width: 3840,
              Height: 2160,
              BitRate: 54_000_000,
              BitDepth: 10,
              VideoRange: "HDR",
              VideoRangeType: "HDR10",
              Title: "4K HEVC Main 10 HDR10",
              DisplayTitle: "4K HEVC HDR10",
            },
            {
              Index: 1,
              Type: "Audio",
              Codec: "truehd",
              Language: "eng",
              Channels: 8,
              ChannelLayout: "7.1",
              BitRate: 4_200_000,
              Title: "English TrueHD 7.1 Atmos",
              DisplayTitle: "English TrueHD 7.1 Atmos",
              IsDefault: true,
            },
            {
              Index: 2,
              Type: "Audio",
              Codec: "ac3",
              Language: "chi",
              Channels: 6,
              ChannelLayout: "5.1",
              BitRate: 640_000,
              Title: "国语配音 AC3 5.1",
              DisplayTitle: "Chinese AC3 5.1",
              IsDefault: false,
            },
            {
              Index: 3,
              Type: "Subtitle",
              Codec: "ass",
              Language: "chi",
              Title: "内嵌简繁特效 ASS",
              DisplayTitle: "内嵌简繁特效 ASS",
              IsDefault: true,
              IsExternal: false,
            },
            {
              Index: 4,
              Type: "Subtitle",
              Codec: "srt",
              Language: "eng",
              Title: "English SDH SRT",
              DisplayTitle: "English SDH SRT",
              IsDefault: false,
              IsExternal: false,
            },
            {
              Index: 5,
              Type: "Subtitle",
              Codec: "srt",
              Language: "zh",
              Title: "外挂中文字幕 SRT",
              DisplayTitle: "外挂中文字幕 SRT",
              IsExternal: true,
              DeliveryMethod: "External",
              DeliveryUrl: "/emby/Videos/mov-a-4k-01/ms-a-4k-hdr/Subtitles/5/Stream.srt",
            },
          ],
        },
        {
          Id: "ms-a-1080p",
          Name: "1080P Web-DL (H264)",
          Path: "/media/movies/Blade.Runner.2049.2017.1080p.WEB-DL.H264.mp4",
          Container: "mp4",
          Size: 6_200_000_000,
          Bitrate: 10_000_000,
          RunTimeTicks: 12 * TICKS_PER_SEC,
          DirectStreamUrl: "/emby/Videos/mov-a-4k-01/stream.mp4?Static=true&MediaSourceId=ms-a-1080p",
          MediaStreams: [
            {
              Index: 0,
              Type: "Video",
              Codec: "h264",
              Width: 1920,
              Height: 1080,
              BitRate: 9_500_000,
              VideoRange: "SDR",
              Title: "1080P H264 High@L4.1",
              DisplayTitle: "1080P H264 SDR",
            },
            {
              Index: 1,
              Type: "Audio",
              Codec: "aac",
              Language: "eng",
              Channels: 2,
              BitRate: 320_000,
              Title: "English AAC 2.0",
              DisplayTitle: "English AAC 2.0",
              IsDefault: true,
            },
          ],
        },
      ],
      Trickplay: {
        "ms-a-4k-hdr": {
          "320": {
            Width: 320,
            Height: 180,
            TileWidth: 2,
            TileHeight: 2,
            ThumbnailCount: 12,
            Interval: 1000,
            Bandwidth: 0,
          },
        },
      },
      _posterFile: "poster_movie.png",
      _backdropFile: "backdrop_movie.png",
      _fixtureFile: "anime_ep01.mkv",
      _dateCreated: "2026-12-20T10:00:00Z",
    },
    {
      Id: "mov-a-4k-02",
      Name: "攻壳机动队 1995 (4K 修复)",
      OriginalTitle: "Ghost in the Shell (Mock)",
      Type: "Movie",
      ParentId: "lib-a-movies",
      ProductionYear: 1995,
      PremiereDate: "1995-11-18T00:00:00.0000000Z",
      ProviderIds: {
        Tmdb: "9323",
        Imdb: "tt0113568",
      },
      CommunityRating: 9.0,
      CriticRating: 96,
      OfficialRating: "PG-13",
      Overview: "赛博朋克动画电影经典修复版，用于类型筛选、年份筛选及相似推荐测试。",
      Genres: ["科幻", "动画"],
      Studios: [{ Id: "studio-a-2", Name: "Production I.G Mock" }],
      People: [
        { Id: "person-a-dir", Name: "丹尼斯·维伦纽瓦", Role: "监修", Type: "Director", PrimaryImageTag: "tag-person-dir" },
      ],
      RunTimeTicks: 6 * TICKS_PER_SEC,
      PrimaryImageAspectRatio: 2 / 3,
      ImageTags: { Primary: "tag-mov-a-02" },
      BackdropImageTags: ["tag-bd-mov-a-02"],
      UserData: {
        PlaybackPositionTicks: 0,
        PlayCount: 0,
        IsFavorite: false,
        Played: false,
      },
      Chapters: [
        { StartPositionTicks: 0, Name: "Intro" },
        { StartPositionTicks: 3 * TICKS_PER_SEC, Name: "Main" },
      ],
      MediaSources: [
        {
          Id: "ms-a-gits-4k",
          Name: "4K Remastered (MP4)",
          Path: "/media/movies/Ghost.in.the.Shell.1995.2160p.mp4",
          Container: "mp4",
          Size: 12_000_000_000,
          Bitrate: 25_000_000,
          RunTimeTicks: 6 * TICKS_PER_SEC,
          DirectStreamUrl: "/emby/Videos/mov-a-4k-02/stream.mp4?Static=true&MediaSourceId=ms-a-gits-4k",
          MediaStreams: [
            {
              Index: 0,
              Type: "Video",
              Codec: "h264",
              Width: 3840,
              Height: 2160,
              BitRate: 24_000_000,
              Title: "4K UHD H264",
              DisplayTitle: "4K UHD H264",
            },
            {
              Index: 1,
              Type: "Audio",
              Codec: "aac",
              Language: "jpn",
              Channels: 2,
              BitRate: 320_000,
              Title: "Japanese AAC 2.0",
              DisplayTitle: "Japanese AAC 2.0",
              IsDefault: true,
            },
          ],
        },
      ],
      _posterFile: "poster_movie.png",
      _backdropFile: "backdrop_movie.png",
      _fixtureFile: "movie_4k_mock.mp4",
      _hasBif: true,
      _dateCreated: "2026-12-18T10:00:00Z",
    },
    {
      Id: "ser-a-eva",
      Name: "新世纪福音战士：终极测试篇",
      OriginalTitle: "Neon Genesis Evangelion: NERV Test",
      Type: "Series",
      ParentId: "lib-a-movies",
      ProductionYear: 2024,
      PremiereDate: "2024-04-01T00:00:00.0000000Z",
      ProviderIds: {
        Tmdb: "890",
        Imdb: "tt0112159",
        Tvdb: "70350",
      },
      CommunityRating: 9.4,
      Overview: "UHD 影院镜像剧集，用于跨服搜索其他播放源（Series/Episode 匹配）测试。",
      Genres: ["动画", "科幻"],
      PrimaryImageAspectRatio: 2 / 3,
      ImageTags: { Primary: "tag-ser-a-eva" },
      BackdropImageTags: ["tag-bd-ser-a-eva"],
      UserData: {
        IsFavorite: false,
        Played: false,
        UnplayedItemCount: 1,
      },
      _posterFile: "poster_anime.png",
      _backdropFile: "backdrop_anime.png",
      _dateCreated: "2026-12-19T10:00:00Z",
    },
    {
      Id: "sea-a-eva-01",
      Name: "第 1 季",
      Type: "Season",
      SeriesId: "ser-a-eva",
      SeriesName: "新世纪福音战士：终极测试篇",
      ParentId: "ser-a-eva",
      IndexNumber: 1,
      PrimaryImageAspectRatio: 2 / 3,
      ImageTags: { Primary: "tag-sea-a-eva-01" },
      UserData: { UnplayedItemCount: 1 },
      _posterFile: "poster_anime.png",
      _backdropFile: "backdrop_anime.png",
      _dateCreated: "2026-12-19T10:01:00Z",
    },
    {
      Id: "ep-a-eva-01",
      Name: "初号机出击",
      Type: "Episode",
      SeriesId: "ser-a-eva",
      SeriesName: "新世纪福音战士：终极测试篇",
      SeasonId: "sea-a-eva-01",
      SeasonName: "第 1 季",
      ParentId: "sea-a-eva-01",
      IndexNumber: 1,
      ParentIndexNumber: 1,
      ProductionYear: 2024,
      PremiereDate: "2024-04-01T00:00:00.0000000Z",
      ProviderIds: {
        Tmdb: "61932",
        Imdb: "tt0781492",
        Tvdb: "11001",
      },
      CommunityRating: 9.5,
      Overview: "UHD 影院备用分集源。",
      RunTimeTicks: 12 * TICKS_PER_SEC,
      PrimaryImageAspectRatio: 16 / 9,
      ImageTags: { Primary: "tag-ep-a-eva-01" },
      UserData: {
        PlaybackPositionTicks: 0,
        PlayCount: 0,
        IsFavorite: false,
        Played: false,
      },
      MediaSources: [
        {
          Id: "ms-a-eva-uhd",
          Name: "UHD 影院直连原盘 (HEVC)",
          Path: "/media/uhd-mirror/EVA/S01E01.2160p.REMUX.mkv",
          Container: "mkv",
          Size: 4_800_000_000,
          Bitrate: 32_000_000,
          RunTimeTicks: 12 * TICKS_PER_SEC,
          DirectStreamUrl: "/emby/Videos/ep-a-eva-01/stream.mkv?Static=true&MediaSourceId=ms-a-eva-uhd",
          MediaStreams: [
            {
              Index: 0,
              Type: "Video",
              Codec: "hevc",
              Width: 3840,
              Height: 2160,
              BitRate: 30_000_000,
              Title: "4K HEVC",
              DisplayTitle: "4K HEVC",
            },
            {
              Index: 1,
              Type: "Audio",
              Codec: "flac",
              Language: "jpn",
              Channels: 2,
              BitRate: 1_400_000,
              Title: "Japanese FLAC 2.0",
              DisplayTitle: "Japanese FLAC 2.0",
              IsDefault: true,
            },
            {
              Index: 2,
              Type: "Subtitle",
              Codec: "ass",
              Language: "chi",
              Title: "简繁特效 ASS",
              DisplayTitle: "简繁特效 ASS",
              IsDefault: true,
              IsExternal: false,
            },
          ],
        },
      ],
      _posterFile: "backdrop_anime.png",
      _backdropFile: "backdrop_anime.png",
      _fixtureFile: "anime_ep01.mkv",
      _dateCreated: "2026-12-19T10:02:00Z",
    },
    {
      Id: "box-a-01",
      Name: "赛博朋克经典合集",
      Type: "BoxSet",
      ParentId: "lib-a-boxsets",
      ProductionYear: 2017,
      CommunityRating: 8.8,
      Overview: "包含《银翼杀手 2049》与《攻壳机动队 1995》的 BoxSet 模拟合集。",
      Genres: ["科幻"],
      PrimaryImageAspectRatio: 2 / 3,
      ImageTags: { Primary: "tag-box-a-01" },
      BackdropImageTags: ["tag-bd-box-a-01"],
      UserData: {
        IsFavorite: false,
        Played: false,
      },
      _childrenIds: ["mov-a-4k-01", "mov-a-4k-02"],
      _posterFile: "poster_boxset.png",
      _backdropFile: "backdrop_movie.png",
      _dateCreated: "2026-12-22T10:00:00Z",
    },
    {
      Id: "mov-a-dv-03",
      Name: "沙丘：4K 杜比视界",
      OriginalTitle: "Dune (Mock Dolby Vision)",
      Type: "Movie",
      ParentId: "lib-a-movies",
      ProductionYear: 2021,
      PremiereDate: "2021-10-22T00:00:00.0000000Z",
      ProviderIds: {
        Tmdb: "438631",
        Imdb: "tt1160419",
      },
      CommunityRating: 8.7,
      OfficialRating: "PG-13",
      Overview: "4K REMUX 杜比视界与 Atmos 音轨测试片源，支持 Hero 轮播与画质筛选矩阵。",
      Genres: ["科幻", "冒险", "动作"],
      People: [
        { Id: "person-a-dir", Name: "丹尼斯·维伦纽瓦", Role: "导演", Type: "Director", PrimaryImageTag: "tag-person-dir" },
      ],
      RunTimeTicks: 6 * TICKS_PER_SEC,
      PrimaryImageAspectRatio: 2 / 3,
      ImageTags: { Primary: "tag-mov-a-dv-03" },
      BackdropImageTags: ["tag-bd-mov-a-dv-03"],
      UserData: {
        PlaybackPositionTicks: 0,
        PlayCount: 0,
        IsFavorite: true,
        Played: false,
      },
      MediaSources: [
        {
          Id: "ms-a-dv-03",
          Name: "4K REMUX (Dolby Vision)",
          Path: "/media/movies/Dune.2021.2160p.UHD.BluRay.REMUX.DV.mkv",
          Container: "mkv",
          Size: 52_000_000_000,
          Bitrate: 62_000_000,
          RunTimeTicks: 6 * TICKS_PER_SEC,
          DirectStreamUrl: "/emby/Videos/mov-a-dv-03/stream.mp4?Static=true&MediaSourceId=ms-a-dv-03",
          MediaStreams: [
            {
              Index: 0,
              Type: "Video",
              Codec: "hevc",
              Width: 3840,
              Height: 2160,
              BitRate: 56_000_000,
              BitDepth: 10,
              VideoRange: "Dolby Vision",
              VideoRangeType: "DOVI",
              Title: "4K HEVC Dolby Vision",
              DisplayTitle: "4K HEVC Dolby Vision",
            },
            {
              Index: 1,
              Type: "Audio",
              Codec: "truehd",
              Language: "eng",
              Channels: 8,
              ChannelLayout: "7.1",
              BitRate: 4_500_000,
              Title: "English TrueHD 7.1 Atmos",
              DisplayTitle: "English TrueHD 7.1 Atmos",
              IsDefault: true,
            },
            {
              Index: 2,
              Type: "Subtitle",
              Codec: "ass",
              Language: "chi",
              Title: "简繁特效 ASS",
              DisplayTitle: "简繁特效 ASS",
              IsDefault: true,
              IsExternal: false,
            },
          ],
        },
      ],
      _posterFile: "poster_scifi.png",
      _backdropFile: "backdrop_scifi.png",
      _fixtureFile: "movie_4k_mock.mp4",
      _dateCreated: "2026-12-27T09:00:00Z",
    },
    {
      Id: "mov-a-1080p-04",
      Name: "星际穿越 (1080P)",
      OriginalTitle: "Interstellar (Mock 1080P)",
      Type: "Movie",
      ParentId: "lib-a-movies",
      ProductionYear: 2014,
      PremiereDate: "2014-11-07T00:00:00.0000000Z",
      ProviderIds: {
        Tmdb: "157336",
        Imdb: "tt0816692",
      },
      CommunityRating: 9.3,
      OfficialRating: "PG-13",
      Overview: "1080P SDR 已观看电影夹具，用于区分画质筛选与未观看筛选子集。",
      Genres: ["科幻", "剧情"],
      RunTimeTicks: 6 * TICKS_PER_SEC,
      PrimaryImageAspectRatio: 2 / 3,
      ImageTags: { Primary: "tag-mov-a-1080p-04" },
      BackdropImageTags: ["tag-bd-mov-a-1080p-04"],
      UserData: {
        PlaybackPositionTicks: 0,
        PlayCount: 1,
        IsFavorite: false,
        Played: true,
        LastPlayedDate: "2026-12-15T10:00:00.0000000Z",
      },
      MediaSources: [
        {
          Id: "ms-a-1080p-04",
          Name: "1080P BluRay H264",
          Path: "/media/movies/Interstellar.2014.1080p.BluRay.mp4",
          Container: "mp4",
          Size: 10_200_000_000,
          Bitrate: 14_000_000,
          RunTimeTicks: 6 * TICKS_PER_SEC,
          DirectStreamUrl: "/emby/Videos/mov-a-1080p-04/stream.mp4?Static=true&MediaSourceId=ms-a-1080p-04",
          MediaStreams: [
            {
              Index: 0,
              Type: "Video",
              Codec: "h264",
              Width: 1920,
              Height: 1080,
              BitRate: 12_000_000,
              VideoRange: "SDR",
              Title: "1080P H264",
              DisplayTitle: "1080P H264 SDR",
            },
            {
              Index: 1,
              Type: "Audio",
              Codec: "aac",
              Language: "eng",
              Channels: 2,
              BitRate: 320_000,
              Title: "English AAC 2.0",
              DisplayTitle: "English AAC 2.0",
              IsDefault: true,
            },
          ],
        },
      ],
      _posterFile: "poster_movie.png",
      _backdropFile: "backdrop_movie.png",
      _fixtureFile: "movie_4k_mock.mp4",
      _dateCreated: "2026-12-15T10:00:00Z",
    },
    {
      Id: "ser-a-westworld",
      Name: "西部世界",
      OriginalTitle: "Westworld",
      Type: "Series",
      ParentId: "lib-a-us-tv",
      ProductionYear: 2016,
      PremiereDate: "2016-10-02T00:00:00.0000000Z",
      CommunityRating: 8.9,
      OfficialRating: "TV-MA",
      Overview: "美剧典藏科幻悬疑剧集夹具。",
      Genres: ["科幻", "悬疑"],
      PrimaryImageAspectRatio: 2 / 3,
      ImageTags: { Primary: "tag-ser-a-westworld" },
      BackdropImageTags: ["tag-bd-ser-a-westworld"],
      UserData: {
        IsFavorite: false,
        Played: true,
        UnplayedItemCount: 0,
      },
      _posterFile: "poster_tv.png",
      _backdropFile: "backdrop_tv.png",
      _dateCreated: "2026-12-16T10:00:00Z",
    },
  ];

  return {
    serverId: "mock-srv-a-id",
    serverName: "UHD 影院",
    version: "4.8.10.0",
    token: MOCK_TOKENS.serverA,
    views,
    people,
    items,
  };
}

function createServerBDataset() {
  const extraLibraries = [
    ["lib-b-cn-movies", "华语院线", "movies"],
    ["lib-b-jpkr-tv", "日韩剧集", "tvshows"],
    ["lib-b-classic-anime", "经典老番", "tvshows"],
    ["lib-b-tokusatsu", "特摄剧场", "tvshows"],
    ["lib-b-concert", "演唱会 Live", "movies"],
    ["lib-b-variety", "综艺真人秀", "tvshows"],
    ["lib-b-family", "家庭动画电影", "movies"],
    ["lib-b-scifi", "科幻高分专区", "movies"],
    ["lib-b-mystery", "悬疑推理剧场", "tvshows"],
    ["lib-b-dovi", "杜比视界专库", "movies"],
    ["lib-b-imax", "IMAX 原盘典藏", "movies"],
    ["lib-b-remux", "高码率 Remux", "movies"],
    ["lib-b-indie", "独立艺术电影", "movies"],
  ].map(([id, name, ctype], idx) => ({
    Id: id,
    Name: name,
    Type: "CollectionFolder",
    CollectionType: ctype,
    PrimaryImageAspectRatio: 16 / 9,
    ImageTags: { Primary: `tag-${id}` },
    _imageFile: idx % 2 === 0 ? "lib_movies.png" : "lib_anime.png",
  }));

  const views = [
    {
      Id: "lib-b-uhd",
      Name: "4K 臻彩电影",
      Type: "CollectionFolder",
      CollectionType: "movies",
      PrimaryImageAspectRatio: 16 / 9,
      ImageTags: { Primary: "tag-lib-b-uhd" },
      _imageFile: "lib_movies.png",
    },
    {
      Id: "lib-b-us-tv",
      Name: "欧美剧集",
      Type: "CollectionFolder",
      CollectionType: "tvshows",
      PrimaryImageAspectRatio: 16 / 9,
      ImageTags: { Primary: "tag-lib-b-us-tv" },
      _imageFile: "lib_tv.png",
    },
    {
      Id: "lib-b-anime",
      Name: "新番动画",
      Type: "CollectionFolder",
      CollectionType: "tvshows",
      PrimaryImageAspectRatio: 16 / 9,
      ImageTags: { Primary: "tag-lib-anime" },
      _imageFile: "lib_anime.png",
    },
    {
      Id: "lib-b-doc",
      Name: "纪录片探索",
      Type: "CollectionFolder",
      CollectionType: "tvshows",
      PrimaryImageAspectRatio: 16 / 9,
      ImageTags: { Primary: "tag-lib-b-doc" },
      _imageFile: "lib_doc.png",
    },
    {
      Id: "lib-b-boxsets",
      Name: "剧场版合集",
      Type: "CollectionFolder",
      CollectionType: "boxsets",
      PrimaryImageAspectRatio: 16 / 9,
      ImageTags: { Primary: "tag-lib-boxset-b" },
      _imageFile: "lib_boxset.png",
    },
    ...extraLibraries,
  ];

  const people = {
    "person-b-dir": {
      Id: "person-b-dir",
      Name: "庵野秀明",
      Type: "Person",
      Role: "Director",
      Overview: "Mock 动画监督资料：负责《新世纪福音战士：终极测试篇》制作。",
      PrimaryImageTag: "tag-person-b-dir",
      ImageTags: { Primary: "tag-person-b-dir" },
      PrimaryImageAspectRatio: 1,
      _imageFile: "person_director.png",
    },
    "person-b-va": {
      Id: "person-b-va",
      Name: "绪方惠美",
      Type: "Person",
      Role: "Actor",
      Overview: "Mock 声优资料：饰演碇真嗣。",
      PrimaryImageTag: "tag-person-b-va",
      ImageTags: { Primary: "tag-person-b-va" },
      PrimaryImageAspectRatio: 1,
      _imageFile: "person_va.png",
    },
    "person-b-va2": {
      Id: "person-b-va2",
      Name: "林原惠美",
      Type: "Person",
      Role: "Actor",
      Overview: "Mock 声优资料：饰演绫波丽。",
      PrimaryImageTag: "tag-person-b-va2",
      ImageTags: { Primary: "tag-person-b-va2" },
      PrimaryImageAspectRatio: 1,
      _imageFile: "person_va.png",
    },
    "person-b-va3": {
      Id: "person-b-va3",
      Name: "宫村优子",
      Type: "Person",
      Role: "Actor",
      Overview: "Mock 声优资料：饰演明日香。",
      PrimaryImageTag: "tag-person-b-va3",
      ImageTags: { Primary: "tag-person-b-va3" },
      PrimaryImageAspectRatio: 1,
      _imageFile: "person_va.png",
    },
    "person-b-comp": {
      Id: "person-b-comp",
      Name: "鹭巢诗郎",
      Type: "Person",
      Role: "Composer",
      Overview: "Mock 配乐资料：负责原声音乐制作。",
      PrimaryImageTag: "tag-person-b-comp",
      ImageTags: { Primary: "tag-person-b-comp" },
      PrimaryImageAspectRatio: 1,
      _imageFile: "person_director.png",
    },
  };

  const evaPeople = [
    { Id: "person-b-dir", Name: "庵野秀明", Role: "总监督", Type: "Director", PrimaryImageTag: "tag-person-b-dir" },
    { Id: "person-b-va", Name: "绪方惠美", Role: "碇真嗣", Type: "Actor", PrimaryImageTag: "tag-person-b-va" },
    { Id: "person-b-va2", Name: "林原惠美", Role: "绫波丽", Type: "Actor", PrimaryImageTag: "tag-person-b-va2" },
    { Id: "person-b-va3", Name: "宫村优子", Role: "明日香", Type: "Actor", PrimaryImageTag: "tag-person-b-va3" },
    { Id: "person-b-comp", Name: "鹭巢诗郎", Role: "音乐", Type: "Composer", PrimaryImageTag: "tag-person-b-comp" },
  ];

  const items = [
    {
      Id: "ser-b-01",
      Name: "新世纪福音战士：终极测试篇",
      OriginalTitle: "Neon Genesis Evangelion: NERV Test",
      Type: "Series",
      ParentId: "lib-b-anime",
      ProductionYear: 2024,
      PremiereDate: "2024-04-01T00:00:00.0000000Z",
      ProviderIds: {
        Tmdb: "890",
        Imdb: "tt0112159",
        Tvdb: "70350",
      },
      CommunityRating: 9.4,
      OfficialRating: "TV-14",
      Overview: "面向 Anime4K 着色器、内封 ASS 字幕、外挂 SRT、章节刻度、MediaSegments 跳过片头片尾及弹弹play 弹幕联动的多季剧集测试夹具。",
      Genres: ["动画", "机甲", "科幻"],
      Studios: [{ Id: "studio-b-1", Name: "Khara Mock" }],
      People: evaPeople,
      RunTimeTicks: 12 * TICKS_PER_SEC,
      PrimaryImageAspectRatio: 2 / 3,
      ImageTags: { Primary: "tag-ser-b-01", Logo: "tag-logo-eva" },
      BackdropImageTags: ["tag-bd-ser-b-01"],
      UserData: {
        IsFavorite: true,
        Played: false,
        UnplayedItemCount: 4,
      },
      _posterFile: "poster_anime.png",
      _backdropFile: "backdrop_anime.png",
      _logoFile: "logo_eva.png",
      _dateCreated: "2026-12-25T10:00:00Z",
    },
    {
      Id: "sea-b-01",
      Name: "第 1 季",
      Type: "Season",
      SeriesId: "ser-b-01",
      SeriesName: "新世纪福音战士：终极测试篇",
      ParentId: "ser-b-01",
      IndexNumber: 1,
      PrimaryImageAspectRatio: 2 / 3,
      ImageTags: { Primary: "tag-sea-b-01" },
      UserData: {
        UnplayedItemCount: 2,
      },
      _posterFile: "poster_anime.png",
      _backdropFile: "backdrop_anime.png",
      _dateCreated: "2026-12-25T10:01:00Z",
    },
    {
      Id: "sea-b-02",
      Name: "第 2 季",
      Type: "Season",
      SeriesId: "ser-b-01",
      SeriesName: "新世纪福音战士：终极测试篇",
      ParentId: "ser-b-01",
      IndexNumber: 2,
      PrimaryImageAspectRatio: 2 / 3,
      ImageTags: { Primary: "tag-sea-b-02" },
      UserData: {
        UnplayedItemCount: 2,
      },
      _posterFile: "poster_anime.png",
      _backdropFile: "backdrop_anime.png",
      _dateCreated: "2026-12-25T10:01:30Z",
    },
    {
      Id: "ep-b-01",
      Name: "初号机出击",
      Type: "Episode",
      SeriesId: "ser-b-01",
      SeriesName: "新世纪福音战士：终极测试篇",
      SeasonId: "sea-b-01",
      SeasonName: "第 1 季",
      ParentId: "sea-b-01",
      IndexNumber: 1,
      ParentIndexNumber: 1,
      ProductionYear: 2024,
      PremiereDate: "2024-04-01T00:00:00.0000000Z",
      ProviderIds: {
        Tmdb: "61932",
        Imdb: "tt0781492",
        Tvdb: "11001",
      },
      CommunityRating: 9.5,
      OfficialRating: "TV-14",
      Genres: ["动画", "机甲", "科幻"],
      Studios: [{ Id: "studio-b-1", Name: "Khara Mock" }],
      People: evaPeople,
      Overview: "包含 3 个章节 (Intro 0-3s / Main 3-9s / Outro 9-12s) 与内嵌 ASS 字幕。",
      RunTimeTicks: 12 * TICKS_PER_SEC,
      PrimaryImageAspectRatio: 16 / 9,
      ImageTags: { Primary: "tag-ep-b-01" },
      ParentLogoItemId: "ser-b-01",
      ParentLogoImageTag: "tag-logo-eva",
      ParentBackdropItemId: "ser-b-01",
      ParentBackdropImageTags: ["tag-bd-ser-b-01"],
      SeriesPrimaryImageTag: "tag-ser-b-01",
      UserData: {
        PlaybackPositionTicks: 2 * TICKS_PER_SEC,
        PlayCount: 0,
        IsFavorite: false,
        Played: false,
        PlayedPercentage: 16.7,
        LastPlayedDate: "2026-12-28T06:15:00.0000000Z",
      },
      Chapters: [
        { StartPositionTicks: 0, Name: "Intro" },
        { StartPositionTicks: 3 * TICKS_PER_SEC, Name: "Main" },
        { StartPositionTicks: 9 * TICKS_PER_SEC, Name: "Outro" },
      ],
      MediaSources: [
        {
          Id: "ms-b-4k",
          Name: "4K HDR10 BDRip (Anime4K 适用)",
          Path: "/media/anime/EVA/S01E01.4K.HDR10.BDRip.mkv",
          Container: "mkv",
          Size: 2_400_000_000,
          Bitrate: 18_000_000,
          RunTimeTicks: 12 * TICKS_PER_SEC,
          DirectStreamUrl: "/emby/Videos/ep-b-01/stream.mkv?Static=true&MediaSourceId=ms-b-4k",
          MediaStreams: [
            {
              Index: 0,
              Type: "Video",
              Codec: "h264",
              Width: 1280,
              Height: 720,
              BitRate: 4_500_000,
              VideoRange: "SDR",
              Title: "720P H264 High@L4.1",
              DisplayTitle: "720P H264 (Mock Anime)",
            },
            {
              Index: 1,
              Type: "Audio",
              Codec: "aac",
              Language: "jpn",
              Channels: 2,
              ChannelLayout: "stereo",
              BitRate: 320_000,
              Title: "日语原声 AAC 2.0",
              DisplayTitle: "Japanese AAC 2.0",
              IsDefault: true,
            },
            {
              Index: 2,
              Type: "Audio",
              Codec: "flac",
              Language: "chi",
              Channels: 2,
              ChannelLayout: "stereo",
              BitRate: 1_200_000,
              Title: "国语配音 FLAC 2.0",
              DisplayTitle: "Chinese FLAC 2.0",
              IsDefault: false,
            },
            {
              Index: 3,
              Type: "Subtitle",
              Codec: "ass",
              Language: "chi",
              Title: "内嵌繁简特效 ASS",
              DisplayTitle: "内嵌繁简特效 ASS",
              IsDefault: true,
              IsExternal: false,
            },
            {
              Index: 4,
              Type: "Subtitle",
              Codec: "ass",
              Language: "jpn",
              Title: "日本語字幕 ASS",
              DisplayTitle: "日本語字幕 ASS",
              IsDefault: false,
              IsExternal: false,
            },
            {
              Index: 5,
              Type: "Subtitle",
              Codec: "srt",
              Language: "zh",
              Title: "外挂简中字幕 SRT",
              DisplayTitle: "外挂简中字幕 SRT",
              IsExternal: true,
              DeliveryMethod: "External",
              DeliveryUrl: "/emby/Videos/ep-b-01/ms-b-4k/Subtitles/5/Stream.srt",
            },
            {
              Index: 6,
              Type: "Subtitle",
              Codec: "ass",
              Language: "jpn",
              Title: "外挂日语特效 ASS",
              DisplayTitle: "外挂日语特效 ASS",
              IsExternal: true,
              DeliveryMethod: "External",
              DeliveryUrl: "/emby/Videos/ep-b-01/ms-b-4k/Subtitles/6/Stream.ass",
            },
          ],
        },
        {
          Id: "ms-b-1080p",
          Name: "1080P Web-DL",
          Path: "/media/anime/EVA/S01E01.1080p.WebDL.mkv",
          Container: "mkv",
          Size: 1_100_000_000,
          Bitrate: 8_000_000,
          RunTimeTicks: 12 * TICKS_PER_SEC,
          DirectStreamUrl: "/emby/Videos/ep-b-01/stream.mkv?Static=true&MediaSourceId=ms-b-1080p",
          MediaStreams: [
            {
              Index: 0,
              Type: "Video",
              Codec: "h264",
              Width: 1280,
              Height: 720,
              BitRate: 4_000_000,
              Title: "720P Web-DL",
              DisplayTitle: "720P Web-DL",
            },
            {
              Index: 1,
              Type: "Audio",
              Codec: "aac",
              Language: "jpn",
              Channels: 2,
              BitRate: 256_000,
              Title: "Japanese AAC 2.0",
              DisplayTitle: "Japanese AAC 2.0",
              IsDefault: true,
            },
          ],
        },
      ],
      _posterFile: "backdrop_anime.png",
      _backdropFile: "backdrop_anime.png",
      _fixtureFile: "anime_ep01.mkv",
      _dateCreated: "2026-12-25T10:02:00Z",
    },
    {
      Id: "ep-b-02",
      Name: "朗基努斯之枪",
      Type: "Episode",
      SeriesId: "ser-b-01",
      SeriesName: "新世纪福音战士：终极测试篇",
      SeasonId: "sea-b-01",
      SeasonName: "第 1 季",
      ParentId: "sea-b-01",
      IndexNumber: 2,
      ParentIndexNumber: 1,
      ProductionYear: 2024,
      PremiereDate: "2024-04-08T00:00:00.0000000Z",
      ProviderIds: {
        Tmdb: "61933",
        Tvdb: "11002",
      },
      CommunityRating: 9.3,
      Overview: "NextUp 测试集数，验证跨服 Next Up 与连播切换。",
      RunTimeTicks: 12 * TICKS_PER_SEC,
      PrimaryImageAspectRatio: 16 / 9,
      ImageTags: { Primary: "tag-ep-b-02" },
      ParentLogoItemId: "ser-b-01",
      ParentLogoImageTag: "tag-logo-eva",
      ParentBackdropItemId: "ser-b-01",
      ParentBackdropImageTags: ["tag-bd-ser-b-01"],
      SeriesPrimaryImageTag: "tag-ser-b-01",
      UserData: {
        PlaybackPositionTicks: 0,
        PlayCount: 0,
        IsFavorite: false,
        Played: false,
      },
      Chapters: [
        { StartPositionTicks: 0, Name: "Intro" },
        { StartPositionTicks: 3 * TICKS_PER_SEC, Name: "Main" },
        { StartPositionTicks: 9 * TICKS_PER_SEC, Name: "Outro" },
      ],
      MediaSources: [
        {
          Id: "ms-b-ep2",
          Name: "1080P Web-DL",
          Path: "/media/anime/EVA/S01E02.1080p.WebDL.mkv",
          Container: "mkv",
          Size: 1_200_000_000,
          Bitrate: 8_500_000,
          RunTimeTicks: 12 * TICKS_PER_SEC,
          DirectStreamUrl: "/emby/Videos/ep-b-02/stream.mkv?Static=true&MediaSourceId=ms-b-ep2",
          MediaStreams: [
            {
              Index: 0,
              Type: "Video",
              Codec: "h264",
              Width: 1280,
              Height: 720,
              BitRate: 4_200_000,
              Title: "720P H264",
              DisplayTitle: "720P H264",
            },
            {
              Index: 1,
              Type: "Audio",
              Codec: "aac",
              Language: "jpn",
              Channels: 2,
              BitRate: 256_000,
              Title: "Japanese AAC 2.0",
              DisplayTitle: "Japanese AAC 2.0",
              IsDefault: true,
            },
            {
              Index: 2,
              Type: "Audio",
              Codec: "aac",
              Language: "chi",
              Channels: 2,
              BitRate: 256_000,
              Title: "Chinese AAC 2.0",
              DisplayTitle: "Chinese AAC 2.0",
              IsDefault: false,
            },
            {
              Index: 3,
              Type: "Subtitle",
              Codec: "ass",
              Language: "chi",
              Title: "内嵌简繁特效 ASS",
              DisplayTitle: "内嵌简繁特效 ASS",
              IsDefault: true,
              IsExternal: false,
            },
            {
              Index: 4,
              Type: "Subtitle",
              Codec: "srt",
              Language: "zh",
              Title: "第2集外挂字幕 SRT",
              DisplayTitle: "第2集外挂字幕 SRT",
              IsExternal: true,
              DeliveryMethod: "External",
              DeliveryUrl: "/emby/Videos/ep-b-02/ms-b-ep2/Subtitles/4/Stream.srt",
            },
          ],
        },
      ],
      _posterFile: "backdrop_anime.png",
      _backdropFile: "backdrop_anime.png",
      _fixtureFile: "anime_ep01.mkv",
      _dateCreated: "2026-12-26T10:02:00Z",
    },
    {
      Id: "mov-b-br2049",
      Name: "银翼杀手 2049：4K 典藏版",
      OriginalTitle: "Blade Runner 2049 (Mock UHD)",
      Type: "Movie",
      ParentId: "lib-b-anime",
      ProductionYear: 2017,
      PremiereDate: "2017-10-06T00:00:00.0000000Z",
      ProviderIds: {
        Tmdb: "335984",
        Imdb: "tt1856101",
      },
      CommunityRating: 8.6,
      OfficialRating: "R",
      Overview: "Anime 动漫服备用电影源，用于跨服搜索其他播放源与聚合搜索匹配。",
      Genres: ["科幻", "动作"],
      RunTimeTicks: 12 * TICKS_PER_SEC,
      PrimaryImageAspectRatio: 2 / 3,
      ImageTags: { Primary: "tag-mov-b-br2049" },
      BackdropImageTags: ["tag-bd-mov-b-br2049"],
      UserData: {
        PlaybackPositionTicks: 0,
        PlayCount: 0,
        IsFavorite: false,
        Played: false,
      },
      MediaSources: [
        {
          Id: "ms-b-br2049-1080p",
          Name: "Anime服 1080P HEVC 备用源",
          Path: "/media/anime-hub/Blade.Runner.2049.2017.1080p.HEVC.mkv",
          Container: "mkv",
          Size: 8_400_000_000,
          Bitrate: 12_000_000,
          RunTimeTicks: 12 * TICKS_PER_SEC,
          DirectStreamUrl: "/emby/Videos/mov-b-br2049/stream.mkv?Static=true&MediaSourceId=ms-b-br2049-1080p",
          MediaStreams: [
            {
              Index: 0,
              Type: "Video",
              Codec: "hevc",
              Width: 1920,
              Height: 1080,
              BitRate: 11_000_000,
              Title: "1080P HEVC",
              DisplayTitle: "1080P HEVC",
            },
            {
              Index: 1,
              Type: "Audio",
              Codec: "aac",
              Language: "eng",
              Channels: 2,
              BitRate: 320_000,
              Title: "English AAC 2.0",
              DisplayTitle: "English AAC 2.0",
              IsDefault: true,
            },
            {
              Index: 2,
              Type: "Subtitle",
              Codec: "srt",
              Language: "chi",
              Title: "简体中文字幕 SRT",
              DisplayTitle: "简体中文字幕 SRT",
              IsDefault: true,
              IsExternal: false,
            },
          ],
        },
      ],
      _posterFile: "poster_movie.png",
      _backdropFile: "backdrop_movie.png",
      _fixtureFile: "anime_ep01.mkv",
      _dateCreated: "2026-12-24T10:00:00Z",
    },
    {
      Id: "box-b-01",
      Name: "EVA 剧场版全集",
      Type: "BoxSet",
      ParentId: "lib-b-boxsets",
      ProductionYear: 2024,
      CommunityRating: 9.6,
      Overview: "包含《新世纪福音战士：终极测试篇》的动漫 BoxSet 合集。",
      Genres: ["动画", "机甲"],
      PrimaryImageAspectRatio: 2 / 3,
      ImageTags: { Primary: "tag-box-b-01" },
      BackdropImageTags: ["tag-bd-box-b-01"],
      UserData: {
        IsFavorite: false,
        Played: false,
      },
      _childrenIds: ["ser-b-01"],
      _posterFile: "poster_boxset.png",
      _backdropFile: "backdrop_anime.png",
      _dateCreated: "2026-12-26T12:00:00Z",
    },
    {
      Id: "ep-b-03",
      Name: "第三新东京市",
      Type: "Episode",
      SeriesId: "ser-b-01",
      SeriesName: "新世纪福音战士：终极测试篇",
      SeasonId: "sea-b-02",
      SeasonName: "第 2 季",
      ParentId: "sea-b-02",
      IndexNumber: 1,
      ParentIndexNumber: 2,
      ProductionYear: 2024,
      PremiereDate: "2024-10-01T00:00:00.0000000Z",
      ProviderIds: {
        Tmdb: "61934",
        Tvdb: "11003",
      },
      CommunityRating: 9.6,
      OfficialRating: "TV-14",
      Genres: ["动画", "机甲", "科幻"],
      People: evaPeople,
      Overview: "第 2 季首集：用于 infuse 详情页与播放器右侧抽屉多季切换测试。",
      RunTimeTicks: 12 * TICKS_PER_SEC,
      PrimaryImageAspectRatio: 16 / 9,
      ImageTags: { Primary: "tag-ep-b-03" },
      ParentLogoItemId: "ser-b-01",
      ParentLogoImageTag: "tag-logo-eva",
      ParentBackdropItemId: "ser-b-01",
      ParentBackdropImageTags: ["tag-bd-ser-b-01"],
      SeriesPrimaryImageTag: "tag-ser-b-01",
      UserData: {
        PlaybackPositionTicks: 0,
        PlayCount: 0,
        IsFavorite: false,
        Played: false,
      },
      Chapters: [
        { StartPositionTicks: 0, Name: "Intro" },
        { StartPositionTicks: 3 * TICKS_PER_SEC, Name: "Main" },
        { StartPositionTicks: 9 * TICKS_PER_SEC, Name: "Outro" },
      ],
      MediaSources: [
        {
          Id: "ms-b-ep3",
          Name: "4K HDR10 BDRip (S02E01)",
          Path: "/media/anime/EVA/S02E01.4K.HDR10.mkv",
          Container: "mkv",
          Size: 2_600_000_000,
          Bitrate: 19_000_000,
          RunTimeTicks: 12 * TICKS_PER_SEC,
          DirectStreamUrl: "/emby/Videos/ep-b-03/stream.mkv?Static=true&MediaSourceId=ms-b-ep3",
          MediaStreams: [
            {
              Index: 0,
              Type: "Video",
              Codec: "hevc",
              Width: 3840,
              Height: 2160,
              BitRate: 17_500_000,
              BitDepth: 10,
              VideoRange: "HDR",
              VideoRangeType: "HDR10",
              Title: "4K HEVC HDR10",
              DisplayTitle: "4K HEVC HDR10",
            },
            {
              Index: 1,
              Type: "Audio",
              Codec: "flac",
              Language: "jpn",
              Channels: 2,
              BitRate: 1_400_000,
              Title: "日语原声 FLAC 2.0",
              DisplayTitle: "Japanese FLAC 2.0",
              IsDefault: true,
            },
            {
              Index: 2,
              Type: "Subtitle",
              Codec: "ass",
              Language: "chi",
              Title: "内嵌繁简特效 ASS",
              DisplayTitle: "内嵌繁简特效 ASS",
              IsDefault: true,
              IsExternal: false,
            },
          ],
        },
      ],
      _posterFile: "backdrop_anime.png",
      _backdropFile: "backdrop_anime.png",
      _fixtureFile: "anime_ep01.mkv",
      _dateCreated: "2026-12-26T14:00:00Z",
    },
    {
      Id: "ep-b-04",
      Name: "破晓的序曲",
      Type: "Episode",
      SeriesId: "ser-b-01",
      SeriesName: "新世纪福音战士：终极测试篇",
      SeasonId: "sea-b-02",
      SeasonName: "第 2 季",
      ParentId: "sea-b-02",
      IndexNumber: 2,
      ParentIndexNumber: 2,
      ProductionYear: 2024,
      PremiereDate: "2024-10-08T00:00:00.0000000Z",
      ProviderIds: {
        Tmdb: "61935",
        Tvdb: "11004",
      },
      CommunityRating: 9.4,
      OfficialRating: "TV-14",
      Genres: ["动画", "机甲", "科幻"],
      People: evaPeople,
      Overview: "第 2 季第 2 集：用于剧集连播与多季列表展示。",
      RunTimeTicks: 12 * TICKS_PER_SEC,
      PrimaryImageAspectRatio: 16 / 9,
      ImageTags: { Primary: "tag-ep-b-04" },
      ParentBackdropItemId: "ser-b-01",
      ParentBackdropImageTags: ["tag-bd-ser-b-01"],
      SeriesPrimaryImageTag: "tag-ser-b-01",
      UserData: {
        PlaybackPositionTicks: 0,
        PlayCount: 0,
        IsFavorite: false,
        Played: false,
      },
      Chapters: [
        { StartPositionTicks: 0, Name: "Intro" },
        { StartPositionTicks: 3 * TICKS_PER_SEC, Name: "Main" },
        { StartPositionTicks: 9 * TICKS_PER_SEC, Name: "Outro" },
      ],
      MediaSources: [
        {
          Id: "ms-b-ep4",
          Name: "1080P Web-DL (S02E02)",
          Path: "/media/anime/EVA/S02E02.1080p.mkv",
          Container: "mkv",
          Size: 1_300_000_000,
          Bitrate: 9_000_000,
          RunTimeTicks: 12 * TICKS_PER_SEC,
          DirectStreamUrl: "/emby/Videos/ep-b-04/stream.mkv?Static=true&MediaSourceId=ms-b-ep4",
          MediaStreams: [
            {
              Index: 0,
              Type: "Video",
              Codec: "h264",
              Width: 1920,
              Height: 1080,
              BitRate: 8_200_000,
              VideoRange: "SDR",
              Title: "1080P H264",
              DisplayTitle: "1080P H264 SDR",
            },
            {
              Index: 1,
              Type: "Audio",
              Codec: "aac",
              Language: "jpn",
              Channels: 2,
              BitRate: 320_000,
              Title: "Japanese AAC 2.0",
              DisplayTitle: "Japanese AAC 2.0",
              IsDefault: true,
            },
          ],
        },
      ],
      _posterFile: "backdrop_anime.png",
      _backdropFile: "backdrop_anime.png",
      _fixtureFile: "anime_ep01.mkv",
      _dateCreated: "2026-12-26T14:05:00Z",
    },
    {
      Id: "mov-b-dune-dv",
      Name: "沙丘：第二部",
      OriginalTitle: "Dune: Part Two",
      Type: "Movie",
      ParentId: "lib-b-uhd",
      ProductionYear: 2024,
      PremiereDate: "2024-03-01T00:00:00.0000000Z",
      ProviderIds: {
        Tmdb: "693134",
        Imdb: "tt15239678",
      },
      CommunityRating: 8.9,
      OfficialRating: "PG-13",
      Overview: "保罗·厄崔迪与弗雷曼人并肩作战，在厄拉科斯星海掀起反抗帝国的风暴。支持 4K REMUX 杜比视界与全景声直出。",
      Genres: ["科幻", "动作", "冒险"],
      People: [
        { Id: "person-b-dir", Name: "庵野秀明", Role: "特邀监修", Type: "Director", PrimaryImageTag: "tag-person-b-dir" },
      ],
      RunTimeTicks: 6 * TICKS_PER_SEC,
      PrimaryImageAspectRatio: 2 / 3,
      ImageTags: { Primary: "tag-mov-b-dune-dv" },
      BackdropImageTags: ["tag-bd-mov-b-dune-dv"],
      UserData: {
        PlaybackPositionTicks: 2 * TICKS_PER_SEC,
        PlayCount: 0,
        IsFavorite: true,
        Played: false,
        PlayedPercentage: 33.3,
        LastPlayedDate: "2026-12-28T07:00:00.0000000Z",
      },
      Chapters: [
        { StartPositionTicks: 0, Name: "Intro" },
        { StartPositionTicks: 3 * TICKS_PER_SEC, Name: "Main" },
      ],
      MediaSources: [
        {
          Id: "ms-b-dune-dv",
          Name: "4K REMUX (Dolby Vision + Atmos)",
          Path: "/media/movies/Dune.Part.Two.2024.2160p.UHD.BluRay.REMUX.DV.mp4",
          Container: "mp4",
          Size: 64_000_000_000,
          Bitrate: 68_000_000,
          RunTimeTicks: 6 * TICKS_PER_SEC,
          DirectStreamUrl: "/emby/Videos/mov-b-dune-dv/stream.mp4?Static=true&MediaSourceId=ms-b-dune-dv",
          Trickplay: {
            "320": {
              Width: 320,
              Height: 180,
              TileWidth: 2,
              TileHeight: 2,
              ThumbnailCount: 12,
              Interval: 1000,
              Bandwidth: 0,
            },
          },
          MediaStreams: [
            {
              Index: 0,
              Type: "Video",
              Codec: "hevc",
              Width: 3840,
              Height: 2160,
              BitRate: 62_000_000,
              BitDepth: 10,
              VideoRange: "Dolby Vision",
              VideoRangeType: "DOVI",
              Title: "4K HEVC Dolby Vision",
              DisplayTitle: "4K HEVC Dolby Vision",
            },
            {
              Index: 1,
              Type: "Audio",
              Codec: "truehd",
              Language: "eng",
              Channels: 8,
              ChannelLayout: "7.1",
              BitRate: 4_800_000,
              Title: "English TrueHD 7.1 Atmos",
              DisplayTitle: "English TrueHD 7.1 Atmos",
              IsDefault: true,
            },
            {
              Index: 2,
              Type: "Subtitle",
              Codec: "ass",
              Language: "chi",
              Title: "简繁双语特效 ASS",
              DisplayTitle: "简繁双语特效 ASS",
              IsDefault: true,
              IsExternal: false,
            },
            {
              Index: 3,
              Type: "Subtitle",
              Codec: "srt",
              Language: "eng",
              Title: "English SDH SRT",
              DisplayTitle: "English SDH SRT",
              IsDefault: false,
              IsExternal: false,
            },
          ],
        },
        {
          Id: "ms-b-dune-1080p",
          Name: "1080P Web-DL (H264)",
          Path: "/media/movies/Dune.Part.Two.2024.1080p.mp4",
          Container: "mp4",
          Size: 7_800_000_000,
          Bitrate: 11_000_000,
          RunTimeTicks: 6 * TICKS_PER_SEC,
          DirectStreamUrl: "/emby/Videos/mov-b-dune-dv/stream.mp4?Static=true&MediaSourceId=ms-b-dune-1080p",
          MediaStreams: [
            {
              Index: 0,
              Type: "Video",
              Codec: "h264",
              Width: 1920,
              Height: 1080,
              BitRate: 10_000_000,
              VideoRange: "SDR",
              Title: "1080P H264",
              DisplayTitle: "1080P H264 SDR",
            },
            {
              Index: 1,
              Type: "Audio",
              Codec: "aac",
              Language: "eng",
              Channels: 2,
              BitRate: 320_000,
              Title: "English AAC 2.0",
              DisplayTitle: "English AAC 2.0",
              IsDefault: true,
            },
          ],
        },
      ],
      Trickplay: {
        "ms-b-dune-dv": {
          "320": {
            Width: 320,
            Height: 180,
            TileWidth: 2,
            TileHeight: 2,
            ThumbnailCount: 12,
            Interval: 1000,
            Bandwidth: 0,
          },
        },
      },
      _posterFile: "poster_scifi.png",
      _backdropFile: "backdrop_scifi.png",
      _fixtureFile: "movie_4k_mock.mp4",
      _dateCreated: "2026-12-28T10:00:00Z",
    },
    {
      Id: "mov-b-opp-hdr",
      Name: "奥本海默",
      OriginalTitle: "Oppenheimer",
      Type: "Movie",
      ParentId: "lib-b-uhd",
      ProductionYear: 2023,
      PremiereDate: "2023-07-21T00:00:00.0000000Z",
      ProviderIds: {
        Tmdb: "872585",
        Imdb: "tt15398776",
      },
      CommunityRating: 8.8,
      OfficialRating: "R",
      Overview: "4K HDR10 IMAX 已观看影片夹具，用于 4K HDR 画质筛选与未观看过滤对比。",
      Genres: ["剧情", "历史", "传记"],
      RunTimeTicks: 6 * TICKS_PER_SEC,
      PrimaryImageAspectRatio: 2 / 3,
      ImageTags: { Primary: "tag-mov-b-opp-hdr" },
      BackdropImageTags: ["tag-bd-mov-b-opp-hdr"],
      UserData: {
        PlaybackPositionTicks: 0,
        PlayCount: 1,
        IsFavorite: false,
        Played: true,
        LastPlayedDate: "2026-12-20T12:00:00.0000000Z",
      },
      MediaSources: [
        {
          Id: "ms-b-opp-hdr",
          Name: "4K HDR10 IMAX Remux",
          Path: "/media/movies/Oppenheimer.2023.2160p.HDR10.mp4",
          Container: "mp4",
          Size: 55_000_000_000,
          Bitrate: 52_000_000,
          RunTimeTicks: 6 * TICKS_PER_SEC,
          DirectStreamUrl: "/emby/Videos/mov-b-opp-hdr/stream.mp4?Static=true&MediaSourceId=ms-b-opp-hdr",
          MediaStreams: [
            {
              Index: 0,
              Type: "Video",
              Codec: "hevc",
              Width: 3840,
              Height: 2160,
              BitRate: 48_000_000,
              BitDepth: 10,
              VideoRange: "HDR",
              VideoRangeType: "HDR10",
              Title: "4K HEVC HDR10",
              DisplayTitle: "4K HEVC HDR10",
            },
            {
              Index: 1,
              Type: "Audio",
              Codec: "dts",
              Language: "eng",
              Channels: 6,
              ChannelLayout: "5.1",
              BitRate: 3_500_000,
              Title: "English DTS-HD MA 5.1",
              DisplayTitle: "English DTS-HD MA 5.1",
              IsDefault: true,
            },
          ],
        },
      ],
      _posterFile: "poster_movie.png",
      _backdropFile: "backdrop_movie.png",
      _fixtureFile: "movie_4k_mock.mp4",
      _dateCreated: "2026-12-27T12:00:00Z",
    },
    {
      Id: "mov-b-anime-4k",
      Name: "铃芽之旅 (4K HDR)",
      OriginalTitle: "Suzume",
      Type: "Movie",
      ParentId: "lib-b-anime",
      ProductionYear: 2022,
      PremiereDate: "2022-11-11T00:00:00.0000000Z",
      ProviderIds: {
        Tmdb: "916224",
        Imdb: "tt16428256",
      },
      CommunityRating: 8.3,
      OfficialRating: "PG",
      Overview: "新海诚动画电影 4K HDR10 版，覆盖动画电影类型筛选。",
      Genres: ["动画", "奇幻", "冒险"],
      RunTimeTicks: 6 * TICKS_PER_SEC,
      PrimaryImageAspectRatio: 2 / 3,
      ImageTags: { Primary: "tag-mov-b-anime-4k" },
      BackdropImageTags: ["tag-bd-mov-b-anime-4k"],
      UserData: {
        PlaybackPositionTicks: 0,
        PlayCount: 0,
        IsFavorite: false,
        Played: false,
      },
      MediaSources: [
        {
          Id: "ms-b-suzume-hdr",
          Name: "4K HDR10 BDRip",
          Path: "/media/anime/Suzume.2022.2160p.HDR10.mp4",
          Container: "mp4",
          Size: 18_000_000_000,
          Bitrate: 28_000_000,
          RunTimeTicks: 6 * TICKS_PER_SEC,
          DirectStreamUrl: "/emby/Videos/mov-b-anime-4k/stream.mp4?Static=true&MediaSourceId=ms-b-suzume-hdr",
          MediaStreams: [
            {
              Index: 0,
              Type: "Video",
              Codec: "hevc",
              Width: 3840,
              Height: 2160,
              BitRate: 26_000_000,
              BitDepth: 10,
              VideoRange: "HDR",
              VideoRangeType: "HDR10",
              Title: "4K HEVC HDR10",
              DisplayTitle: "4K HEVC HDR10",
            },
            {
              Index: 1,
              Type: "Audio",
              Codec: "aac",
              Language: "jpn",
              Channels: 2,
              BitRate: 320_000,
              Title: "Japanese AAC 2.0",
              DisplayTitle: "Japanese AAC 2.0",
              IsDefault: true,
            },
          ],
        },
      ],
      _posterFile: "poster_anime.png",
      _backdropFile: "backdrop_anime.png",
      _fixtureFile: "movie_4k_mock.mp4",
      _dateCreated: "2026-12-26T18:00:00Z",
    },
    {
      Id: "ser-b-arcane",
      Name: "双城之战",
      OriginalTitle: "Arcane",
      Type: "Series",
      ParentId: "lib-b-us-tv",
      ProductionYear: 2024,
      PremiereDate: "2024-11-09T00:00:00.0000000Z",
      ProviderIds: {
        Tmdb: "94605",
        Imdb: "tt11126994",
      },
      CommunityRating: 9.2,
      OfficialRating: "TV-14",
      Overview: "皮尔特沃夫与祖安的双城冲突史诗动画剧集，支持多季选集与 4K DV 剧集展示。",
      Genres: ["动画", "动作", "科幻"],
      People: [
        { Id: "person-b-va", Name: "绪方惠美", Role: "金克丝", Type: "Actor", PrimaryImageTag: "tag-person-b-va" },
      ],
      PrimaryImageAspectRatio: 2 / 3,
      ImageTags: { Primary: "tag-ser-b-arcane" },
      BackdropImageTags: ["tag-bd-ser-b-arcane"],
      UserData: {
        IsFavorite: true,
        Played: false,
        UnplayedItemCount: 2,
      },
      _posterFile: "poster_tv.png",
      _backdropFile: "backdrop_tv.png",
      _dateCreated: "2026-12-27T08:00:00Z",
    },
    {
      Id: "sea-b-arc-01",
      Name: "第 1 季",
      Type: "Season",
      SeriesId: "ser-b-arcane",
      SeriesName: "双城之战",
      ParentId: "ser-b-arcane",
      IndexNumber: 1,
      PrimaryImageAspectRatio: 2 / 3,
      ImageTags: { Primary: "tag-sea-b-arc-01" },
      UserData: { UnplayedItemCount: 1 },
      _posterFile: "poster_tv.png",
      _backdropFile: "backdrop_tv.png",
      _dateCreated: "2026-12-27T08:01:00Z",
    },
    {
      Id: "sea-b-arc-02",
      Name: "第 2 季",
      Type: "Season",
      SeriesId: "ser-b-arcane",
      SeriesName: "双城之战",
      ParentId: "ser-b-arcane",
      IndexNumber: 2,
      PrimaryImageAspectRatio: 2 / 3,
      ImageTags: { Primary: "tag-sea-b-arc-02" },
      UserData: { UnplayedItemCount: 1 },
      _posterFile: "poster_tv.png",
      _backdropFile: "backdrop_tv.png",
      _dateCreated: "2026-12-27T08:02:00Z",
    },
    {
      Id: "ep-b-arc-01",
      Name: "欢迎来到游乐场",
      Type: "Episode",
      SeriesId: "ser-b-arcane",
      SeriesName: "双城之战",
      SeasonId: "sea-b-arc-01",
      SeasonName: "第 1 季",
      ParentId: "sea-b-arc-01",
      IndexNumber: 1,
      ParentIndexNumber: 1,
      ProductionYear: 2021,
      CommunityRating: 9.0,
      Overview: "双城之战第 1 季第 1 集。",
      RunTimeTicks: 12 * TICKS_PER_SEC,
      PrimaryImageAspectRatio: 16 / 9,
      ImageTags: { Primary: "tag-ep-b-arc-01" },
      ParentBackdropItemId: "ser-b-arcane",
      ParentBackdropImageTags: ["tag-bd-ser-b-arcane"],
      SeriesPrimaryImageTag: "tag-ser-b-arcane",
      UserData: { PlaybackPositionTicks: 0, PlayCount: 0, IsFavorite: false, Played: false },
      MediaSources: [
        {
          Id: "ms-b-arc-01",
          Name: "1080P Web-DL",
          Path: "/media/tv/Arcane/S01E01.1080p.mkv",
          Container: "mkv",
          Size: 1_500_000_000,
          Bitrate: 10_000_000,
          RunTimeTicks: 12 * TICKS_PER_SEC,
          DirectStreamUrl: "/emby/Videos/ep-b-arc-01/stream.mkv?Static=true&MediaSourceId=ms-b-arc-01",
          MediaStreams: [
            { Index: 0, Type: "Video", Codec: "h264", Width: 1920, Height: 1080, VideoRange: "SDR", Title: "1080P H264", DisplayTitle: "1080P H264" },
            { Index: 1, Type: "Audio", Codec: "aac", Language: "eng", Channels: 2, Title: "English AAC 2.0", DisplayTitle: "English AAC 2.0", IsDefault: true },
          ],
        },
      ],
      _posterFile: "backdrop_tv.png",
      _backdropFile: "backdrop_tv.png",
      _fixtureFile: "anime_ep01.mkv",
      _dateCreated: "2026-12-27T08:03:00Z",
    },
    {
      Id: "ep-b-arc-02",
      Name: "荆棘与玫瑰",
      Type: "Episode",
      SeriesId: "ser-b-arcane",
      SeriesName: "双城之战",
      SeasonId: "sea-b-arc-02",
      SeasonName: "第 2 季",
      ParentId: "sea-b-arc-02",
      IndexNumber: 5,
      ParentIndexNumber: 2,
      ProductionYear: 2024,
      CommunityRating: 9.4,
      Overview: "双城之战第 2 季第 5 集，4K Dolby Vision + Atmos。",
      RunTimeTicks: 12 * TICKS_PER_SEC,
      PrimaryImageAspectRatio: 16 / 9,
      ImageTags: { Primary: "tag-ep-b-arc-02" },
      ParentBackdropItemId: "ser-b-arcane",
      ParentBackdropImageTags: ["tag-bd-ser-b-arcane"],
      SeriesPrimaryImageTag: "tag-ser-b-arcane",
      UserData: { PlaybackPositionTicks: 0, PlayCount: 0, IsFavorite: false, Played: false },
      MediaSources: [
        {
          Id: "ms-b-arc-02",
          Name: "4K Dolby Vision",
          Path: "/media/tv/Arcane/S02E05.2160p.DV.mkv",
          Container: "mkv",
          Size: 4_200_000_000,
          Bitrate: 28_000_000,
          RunTimeTicks: 12 * TICKS_PER_SEC,
          DirectStreamUrl: "/emby/Videos/ep-b-arc-02/stream.mkv?Static=true&MediaSourceId=ms-b-arc-02",
          MediaStreams: [
            { Index: 0, Type: "Video", Codec: "hevc", Width: 3840, Height: 2160, BitDepth: 10, VideoRange: "Dolby Vision", VideoRangeType: "DOVI", Title: "4K Dolby Vision", DisplayTitle: "4K HEVC Dolby Vision" },
            { Index: 1, Type: "Audio", Codec: "eac3", Language: "eng", Channels: 6, Title: "English EAC3 Atmos", DisplayTitle: "English EAC3 Atmos", IsDefault: true },
          ],
        },
      ],
      _posterFile: "backdrop_tv.png",
      _backdropFile: "backdrop_tv.png",
      _fixtureFile: "anime_ep01.mkv",
      _dateCreated: "2026-12-27T08:04:00Z",
    },
    {
      Id: "ser-b-severance",
      Name: "人生切割术",
      OriginalTitle: "Severance",
      Type: "Series",
      ParentId: "lib-b-us-tv",
      ProductionYear: 2025,
      PremiereDate: "2025-01-17T00:00:00.0000000Z",
      ProviderIds: {
        Tmdb: "95396",
        Imdb: "tt11280740",
      },
      CommunityRating: 9.1,
      OfficialRating: "TV-MA",
      Overview: "非动画类的欧美悬疑惊悚剧集，确保筛选矩阵中「剧集」与「动画」返回独立子集。",
      Genres: ["悬疑", "惊悚", "剧情"],
      PrimaryImageAspectRatio: 2 / 3,
      ImageTags: { Primary: "tag-ser-b-severance" },
      BackdropImageTags: ["tag-bd-ser-b-severance"],
      UserData: {
        IsFavorite: false,
        Played: false,
        UnplayedItemCount: 1,
      },
      _posterFile: "poster_tv.png",
      _backdropFile: "backdrop_tv.png",
      _dateCreated: "2026-12-27T06:00:00Z",
    },
    {
      Id: "ser-b-planet",
      Name: "地球脉动 III",
      OriginalTitle: "Planet Earth III",
      Type: "Series",
      ParentId: "lib-b-doc",
      ProductionYear: 2023,
      PremiereDate: "2023-10-22T00:00:00.0000000Z",
      CommunityRating: 9.7,
      OfficialRating: "TV-G",
      Overview: "4K HDR 自然纪录片系列，用于纪录片分类与高评分排序测试。",
      Genres: ["纪录片", "自然"],
      PrimaryImageAspectRatio: 2 / 3,
      ImageTags: { Primary: "tag-ser-b-planet" },
      BackdropImageTags: ["tag-bd-ser-b-planet"],
      UserData: {
        IsFavorite: true,
        Played: true,
        UnplayedItemCount: 0,
      },
      _posterFile: "poster_scifi.png",
      _backdropFile: "backdrop_scifi.png",
      _dateCreated: "2026-12-25T06:00:00Z",
    },
  ];

  return {
    serverId: "mock-srv-b-id",
    serverName: "Anime 动漫服",
    version: "4.8.10.0",
    token: MOCK_TOKENS.serverB,
    views,
    people,
    items,
  };
}

function stripInternal(item) {
  if (!item || typeof item !== "object") return item;
  const copy = {};
  for (const [k, v] of Object.entries(item)) {
    if (!k.startsWith("_")) copy[k] = v;
  }
  return copy;
}

function readRawBody(req) {
  return new Promise((resolve) => {
    const chunks = [];
    req.on("data", (c) => chunks.push(c));
    req.on("end", () => resolve(Buffer.concat(chunks)));
  });
}

async function readJsonBody(req) {
  const buf = await readRawBody(req);
  const raw = buf.toString("utf8").trim();
  if (!raw) return {};
  try {
    return JSON.parse(raw);
  } catch {
    return {};
  }
}

const MOCK_ASS_SUB = `[Script Info]
Title: NERV Mock Remote ASS
ScriptType: v4.00+
PlayResX: 1280
PlayResY: 720

[V4+ Styles]
Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding
Style: Default,Arial,36,&H00FFFFFF,&H000000FF,&H00000000,&H00000000,0,0,0,0,100,100,0,0,1,2,0,2,10,10,20,1

[Events]
Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text
Dialogue: 0,0:00:00.50,0:00:04.50,Default,,0,0,0,,[Mock ASS] 初号机同步率 400%
Dialogue: 0,0:00:05.00,0:00:10.00,Default,,0,0,0,,[Mock ASS] 第二条字幕轨测试
`;

const MOCK_SRT_SUB = `1
00:00:00,500 --> 00:00:04,000
[Mock OpenSubtitles SRT] 测试外挂字幕第 1 行

2
00:00:04,500 --> 00:00:09,000
[Mock OpenSubtitles SRT] 次字幕 / 远程搜索验证成功
`;

const MOCK_THUMB_JPEG = Buffer.from(
  "/9j/4AAQSkZJRgABAgAAAQABAAD//gAPTGF2YzYzLjEuMTAwAP/bAEMACAQEBAQEBQUFBQUFBgYGBgYGBgYGBgYGBgcHBwgICAcHBwYGBwcICAgICQkJCAgICAkJCgoKDAwLCw4ODhERFP/EAEwAAQAAAAAAAAAAAAAAAAAAAAABAQEBAAAAAAAAAAAAAAAAAAAGBxABAAAAAAAAAAAAAAAAAAAAABEBAAAAAAAAAAAAAAAAAAAAAP/AABEIALQBQAMBIgACEQADEQD/2gAMAwEAAhEDEQA/AAC7ZcAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA/9k=",
  "base64"
);

// 640x360 2x2 sprite sheet of 320x180 Trickplay tiles
const MOCK_SPRITE_JPEG = Buffer.from(
  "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",
  "base64"
);

function buildMockBifBuffer(frameCount = 12, intervalMs = 1000) {
  const headerSize = 64;
  const indexSize = (frameCount + 1) * 8;
  const dataStart = headerSize + indexSize;
  const frameLen = MOCK_THUMB_JPEG.length;
  const totalLen = dataStart + frameCount * frameLen;
  const buf = Buffer.alloc(totalLen);

  // Magic: \x89BIF\r\n\x1a\n
  Buffer.from([0x89, 0x42, 0x49, 0x46, 0x0d, 0x0a, 0x1a, 0x0a]).copy(buf, 0);
  buf.writeUInt32LE(0, 8); // version
  buf.writeUInt32LE(frameCount, 12); // image count
  buf.writeUInt32LE(intervalMs, 16); // timestamp multiplier in ms

  for (let i = 0; i < frameCount; i++) {
    const idxOff = headerSize + i * 8;
    const imgOff = dataStart + i * frameLen;
    buf.writeUInt32LE(i, idxOff);
    buf.writeUInt32LE(imgOff, idxOff + 4);
    MOCK_THUMB_JPEG.copy(buf, imgOff);
  }
  const sentinelOff = headerSize + frameCount * 8;
  buf.writeUInt32LE(0xffffffff, sentinelOff);
  buf.writeUInt32LE(dataStart + frameCount * frameLen, sentinelOff + 4);
  return buf;
}

function sendJson(res, status, data) {
  const payload = JSON.stringify(data);
  res.writeHead(status, {
    "Content-Type": "application/json; charset=utf-8",
    "Content-Length": Buffer.byteLength(payload),
    "Access-Control-Allow-Origin": "*",
    "Access-Control-Allow-Headers": "*",
    "Access-Control-Allow-Methods": "GET,POST,DELETE,HEAD,OPTIONS",
  });
  res.end(payload);
}

function hasValidAuth(req, urlObj, expectedToken) {
  const xTok = req.headers["x-emby-token"];
  if (typeof xTok === "string" && xTok === expectedToken) return true;

  const authHeader = req.headers["x-emby-authorization"] || req.headers["authorization"] || "";
  if (typeof authHeader === "string" && authHeader.includes(`Token="${expectedToken}"`)) {
    return true;
  }
  const qKey = urlObj.searchParams.get("api_key");
  if (qKey && qKey === expectedToken) return true;

  return false;
}

function hasEmbyAuthHeaderOnly(req, expectedToken) {
  const xTok = req.headers["x-emby-token"];
  if (typeof xTok === "string" && xTok === expectedToken) return true;
  const authHeader = req.headers["x-emby-authorization"] || req.headers["authorization"] || "";
  if (typeof authHeader === "string" && authHeader.includes(`Token="${expectedToken}"`)) {
    return true;
  }
  return false;
}

function createEmbyServerHandler(dataset, getCdnBaseUrl, stats, cdnStats) {
  let faultConfig = null; // { status: number, remaining: number } | null

  return http.createServer(async (req, res) => {
    if (req.method === "OPTIONS") {
      res.writeHead(204, {
        "Access-Control-Allow-Origin": "*",
        "Access-Control-Allow-Headers": "*",
        "Access-Control-Allow-Methods": "GET,POST,DELETE,HEAD,OPTIONS",
      });
      return res.end();
    }

    const urlObj = new URL(req.url || "/", "http://127.0.0.1");
    let p = urlObj.pathname;
    if (p.toLowerCase().startsWith("/emby/")) {
      p = p.slice(5);
    } else if (p.toLowerCase() === "/emby") {
      p = "/";
    }

    stats.apiCalls += 1;

    // Test control endpoints
    if (p === "/__mock/fault" && req.method === "POST") {
      const body = await readJsonBody(req);
      faultConfig = body && body.status ? { status: Number(body.status), remaining: Number(body.remaining ?? 1) } : null;
      return sendJson(res, 200, { ok: true, faultConfig });
    }
    if ((p === "/__mock/stats" || p === "/__stats") && req.method === "GET") {
      return sendJson(res, 200, { ...stats, cdn: cdnStats });
    }

    // Optional fault injection for failover tests
    if (faultConfig && faultConfig.remaining > 0) {
      faultConfig.remaining -= 1;
      const status = faultConfig.status;
      if (faultConfig.remaining <= 0) faultConfig = null;
      return sendJson(res, status, { error: `Injected HTTP ${status}` });
    }

    // Public server info
    if (p === "/System/Info/Public" && req.method === "GET") {
      return sendJson(res, 200, {
        ServerName: dataset.serverName,
        Version: dataset.version,
        Id: dataset.serverId,
      });
    }

    // Authenticate by name
    if (p === "/Users/AuthenticateByName" && req.method === "POST") {
      const body = await readJsonBody(req);
      const uname = body.Username ?? body.username ?? "";
      const pw = body.Pw ?? body.pw ?? "";
      if (uname !== MOCK_USER.username || pw !== MOCK_USER.password) {
        return sendJson(res, 401, { error: "Invalid username or password" });
      }
      return sendJson(res, 200, {
        AccessToken: dataset.token,
        ServerId: dataset.serverId,
        User: {
          Id: MOCK_USER.userId,
          Name: MOCK_USER.username,
        },
      });
    }

    // Trickplay sprite tiles (/Videos/{itemId}/Trickplay/{width}/{sheet_idx}.jpg)
    const trickplayMatch = p.match(/^\/Videos\/([^/]+)\/Trickplay\/(\d+)\/(\d+)\.jpg$/i);
    if (trickplayMatch && (req.method === "GET" || req.method === "HEAD")) {
      if (!hasValidAuth(req, urlObj, dataset.token)) {
        return sendJson(res, 403, { error: "Missing or invalid Emby auth" });
      }
      stats.trickplayHits += 1;
      res.writeHead(200, {
        "Content-Type": "image/jpeg",
        "Content-Length": MOCK_SPRITE_JPEG.length,
        "Cache-Control": "public, max-age=3600",
      });
      if (req.method === "HEAD") return res.end();
      return res.end(MOCK_SPRITE_JPEG);
    }

    // Binary .bif seek thumbnail archive (/Videos/{itemId}/index.bif)
    const bifMatch = p.match(/^\/Videos\/([^/]+)\/index\.bif$/i);
    if (bifMatch && (req.method === "GET" || req.method === "HEAD")) {
      if (!hasValidAuth(req, urlObj, dataset.token)) {
        return sendJson(res, 403, { error: "Missing or invalid Emby auth" });
      }
      const item = dataset.items.find((x) => x.Id === bifMatch[1]);
      if (!item?._hasBif && urlObj.searchParams.get("forceBif") !== "1") {
        return sendJson(res, 404, { error: "BIF index not available for item" });
      }
      stats.bifHits += 1;
      const bifBuf = buildMockBifBuffer(12, 1000);
      res.writeHead(200, {
        "Content-Type": "application/octet-stream",
        "Content-Length": bifBuf.length,
        "Cache-Control": "public, max-age=3600",
      });
      if (req.method === "HEAD") return res.end();
      return res.end(bifBuf);
    }

    // Video 302 redirect endpoint -> CDN (enforces auth first, then redirects to CDN)
    const videoMatch = p.match(/^\/Videos\/([^/]+)\/stream\.([^/]+)$/i);
    if (videoMatch && (req.method === "GET" || req.method === "HEAD")) {
      if (!hasValidAuth(req, urlObj, dataset.token)) {
        return sendJson(res, 403, { error: "Missing or invalid Emby auth" });
      }
      const itemId = videoMatch[1];
      const ext = videoMatch[2].toLowerCase();
      const item = dataset.items.find((x) => x.Id === itemId);
      let file = item?._fixtureFile || "anime_ep01.mkv";
      if (ext === "mkv") file = "anime_ep01.mkv";
      else if (ext === "mp4") file = "movie_4k_mock.mp4";
      const location = `${getCdnBaseUrl()}/cdn/${file}?sig=mock-valid`;
      stats.redirects += 1;
      res.writeHead(302, {
        Location: location,
        "Cache-Control": "no-store",
      });
      return res.end();
    }

    // External subtitle delivery
    const subMatch = p.match(/^\/Videos\/([^/]+)\/([^/]+)\/Subtitles\/(\d+)\/Stream\.([^/]+)$/i);
    if (subMatch && req.method === "GET") {
      if (!hasValidAuth(req, urlObj, dataset.token)) {
        return sendJson(res, 403, { error: "Missing or invalid Emby auth" });
      }
      const ext = subMatch[4].toLowerCase();
      const content =
        ext === "ass" || ext === "ssa"
          ? fs.existsSync(path.join(FIXTURES_DIR, "external_sec.ass"))
            ? fs.readFileSync(path.join(FIXTURES_DIR, "external_sec.ass"))
            : Buffer.from(MOCK_ASS_SUB, "utf8")
          : fs.readFileSync(path.join(FIXTURES_DIR, "external_zh.srt"));
      res.writeHead(200, {
        "Content-Type": "text/plain; charset=utf-8",
        "Content-Length": content.length,
      });
      return res.end(content);
    }

    // Enforce X-Emby-Authorization / X-Emby-Token on all remaining authenticated endpoints
    if (!hasValidAuth(req, urlObj, dataset.token)) {
      return sendJson(res, 403, { error: "Unauthorized: X-Emby-Authorization or X-Emby-Token required" });
    }

    // Users/Me & Users
    if (p === "/Users/Me" && req.method === "GET") {
      return sendJson(res, 200, { Id: MOCK_USER.userId, Name: MOCK_USER.username });
    }
    if (p === "/Users" && req.method === "GET") {
      return sendJson(res, 200, [{ Id: MOCK_USER.userId, Name: MOCK_USER.username }]);
    }

    // Images
    const imgMatch = p.match(/^\/Items\/([^/]+)\/Images\/([^/]+)$/i);
    if (imgMatch && req.method === "GET") {
      const itemId = imgMatch[1];
      const imgType = imgMatch[2].toLowerCase();
      const view = dataset.views.find((v) => v.Id === itemId);
      const person = dataset.people[itemId];
      const item = dataset.items.find((i) => i.Id === itemId);

      if (imgType === "logo") {
        if (item && item._logoFile) {
          const buf = fs.readFileSync(path.join(FIXTURES_DIR, item._logoFile));
          res.writeHead(200, {
            "Content-Type": "image/png",
            "Content-Length": buf.length,
            "Cache-Control": "public, max-age=3600",
          });
          return res.end(buf);
        }
        return sendJson(res, 404, { error: "Logo not found" });
      }

      let imgFile = "poster_movie.png";
      if (view) imgFile = view._imageFile;
      else if (person) imgFile = person._imageFile;
      else if (item) {
        imgFile = imgType === "backdrop" ? item._backdropFile || "backdrop_movie.png" : item._posterFile || "poster_movie.png";
      }
      const buf = fs.readFileSync(path.join(FIXTURES_DIR, imgFile));
      res.writeHead(200, {
        "Content-Type": "image/png",
        "Content-Length": buf.length,
        "Cache-Control": "public, max-age=3600",
      });
      return res.end(buf);
    }

    // Views
    const viewsMatch = p.match(/^\/Users\/([^/]+)\/Views$/i);
    if (viewsMatch && req.method === "GET") {
      const items = dataset.views.map((v) => {
        const clean = stripInternal(v);
        const childCount = dataset.items.filter((i) => i.ParentId === v.Id).length;
        if (childCount > 0) {
          clean.ChildCount = childCount;
        }
        return clean;
      });
      return sendJson(res, 200, { Items: items, TotalRecordCount: items.length });
    }

    // Resume
    const resumeMatch = p.match(/^\/Users\/([^/]+)\/Items\/Resume$/i);
    if (resumeMatch && req.method === "GET") {
      const list = dataset.items
        .filter((i) => (i.UserData?.PlaybackPositionTicks ?? 0) > 0)
        .sort((a, b) => (b._dateCreated || "").localeCompare(a._dateCreated || ""))
        .map(stripInternal);
      return sendJson(res, 200, { Items: list, TotalRecordCount: list.length });
    }

    // NextUp
    if (p === "/Shows/NextUp" && req.method === "GET") {
      const list = dataset.items
        .filter((i) => i.Type === "Episode" && !i.UserData?.Played && (i.UserData?.PlaybackPositionTicks ?? 0) === 0)
        .map(stripInternal);
      return sendJson(res, 200, { Items: list, TotalRecordCount: list.length });
    }

    // Latest (Emby returns top-level Array)
    const latestMatch = p.match(/^\/Users\/([^/]+)\/Items\/Latest$/i);
    if (latestMatch && req.method === "GET") {
      const parentId = urlObj.searchParams.get("ParentId");
      const typesParam = urlObj.searchParams.get("IncludeItemTypes");
      const types = typesParam ? typesParam.split(",").map((s) => s.trim()) : null;
      const limit = Number(urlObj.searchParams.get("Limit") || 20);
      let list = dataset.items.filter((i) => {
        if (parentId) {
          if (i.ParentId === parentId) return true;
          if (i.Type === "Episode" && parentId === "lib-b-anime") return false;
          return false;
        }
        if (types) return types.includes(i.Type);
        return ["Movie", "Series"].includes(i.Type);
      });
      list.sort((a, b) => (b._dateCreated || "").localeCompare(a._dateCreated || ""));
      return sendJson(res, 200, list.slice(0, limit).map(stripInternal));
    }

    // Genres
    if (p === "/Genres" && req.method === "GET") {
      const parentId = urlObj.searchParams.get("ParentId");
      const genreSet = new Set();
      for (const item of dataset.items) {
        if (parentId && item.ParentId !== parentId) continue;
        for (const g of item.Genres || []) genreSet.add(g);
      }
      const items = [...genreSet].map((name, idx) => ({ Id: `genre-${idx}`, Name: name }));
      return sendJson(res, 200, { Items: items, TotalRecordCount: items.length });
    }

    // Single item detail (including Person & BoxSet)
    const itemDetailMatch = p.match(/^\/Users\/([^/]+)\/Items\/([^/]+)$/i);
    if (itemDetailMatch && req.method === "GET") {
      const id = itemDetailMatch[2];
      if (dataset.people[id]) {
        return sendJson(res, 200, stripInternal(dataset.people[id]));
      }
      const item = dataset.items.find((i) => i.Id === id);
      if (!item) return sendJson(res, 404, { error: "Item not found" });
      return sendJson(res, 200, stripInternal(item));
    }

    // Items query (ParentId, BoxSet children, SearchTerm, IncludeItemTypes, Genres, Years, Filters, PersonIds, SortBy, SortOrder, Recursive)
    const itemsQueryMatch = p.match(/^\/Users\/([^/]+)\/Items$/i);
    if (itemsQueryMatch && req.method === "GET") {
      const parentId = urlObj.searchParams.get("ParentId");
      const searchTerm = (urlObj.searchParams.get("SearchTerm") || "").trim().toLowerCase();
      const includeTypesRaw = urlObj.searchParams.get("IncludeItemTypes");
      const genresRaw = urlObj.searchParams.get("Genres");
      const yearsRaw = urlObj.searchParams.get("Years");
      const filtersRaw = urlObj.searchParams.get("Filters") || "";
      const personIdsRaw = urlObj.searchParams.get("PersonIds");
      const sortBy = (urlObj.searchParams.get("SortBy") || "DateCreated").toLowerCase();
      const sortOrder = (urlObj.searchParams.get("SortOrder") || "Descending").toLowerCase();
      const startIndex = Number(urlObj.searchParams.get("StartIndex") || 0);
      const limit = Number(urlObj.searchParams.get("Limit") || 50);

      let list = [...dataset.items];

      // BoxSet parent drilldown
      if (parentId) {
        const parentBox = dataset.items.find((i) => i.Id === parentId && i.Type === "BoxSet");
        if (parentBox && Array.isArray(parentBox._childrenIds)) {
          list = list.filter((i) => parentBox._childrenIds.includes(i.Id));
        } else {
          list = list.filter((i) => i.ParentId === parentId);
        }
      }

      if (includeTypesRaw) {
        const allowed = includeTypesRaw.split(",").map((s) => s.trim());
        list = list.filter((i) => allowed.includes(i.Type));
      }

      if (searchTerm) {
        list = list.filter((i) => {
          if (
            i.Name.toLowerCase().includes(searchTerm) ||
            (i.OriginalTitle || "").toLowerCase().includes(searchTerm) ||
            (i.SeriesName || "").toLowerCase().includes(searchTerm) ||
            (i.Genres || []).some((g) => g.toLowerCase().includes(searchTerm))
          ) {
            return true;
          }
          for (const ms of i.MediaSources || []) {
            if ((ms.Name || "").toLowerCase().includes(searchTerm)) return true;
            for (const st of ms.MediaStreams || []) {
              if (
                (st.Title || "").toLowerCase().includes(searchTerm) ||
                (st.DisplayTitle || "").toLowerCase().includes(searchTerm) ||
                (st.VideoRange || "").toLowerCase().includes(searchTerm) ||
                (st.VideoRangeType || "").toLowerCase().includes(searchTerm)
              ) {
                return true;
              }
            }
          }
          return false;
        });
      }

      if (genresRaw) {
        const reqGenres = genresRaw.split(",").map((s) => s.trim());
        list = list.filter((i) => (i.Genres || []).some((g) => reqGenres.includes(g)));
      }

      if (yearsRaw) {
        const reqYears = yearsRaw.split(",").map((s) => Number(s.trim()));
        list = list.filter((i) => reqYears.includes(i.ProductionYear));
      }

      if (filtersRaw.includes("IsFavorite")) {
        list = list.filter((i) => Boolean(i.UserData?.IsFavorite));
      }
      if (filtersRaw.includes("IsUnplayed")) {
        list = list.filter((i) => !i.UserData?.Played);
      }

      if (personIdsRaw) {
        const reqPeople = personIdsRaw.split(",").map((s) => s.trim());
        list = list.filter((i) => (i.People || []).some((pe) => reqPeople.includes(pe.Id)));
      }

      list.sort((a, b) => {
        let cmp = 0;
        if (sortBy.includes("communityrating")) {
          cmp = (a.CommunityRating ?? 0) - (b.CommunityRating ?? 0);
        } else if (sortBy.includes("premieredate")) {
          cmp = (a.PremiereDate || "").localeCompare(b.PremiereDate || "") || (a.ProductionYear ?? 0) - (b.ProductionYear ?? 0);
        } else if (sortBy.includes("productionyear")) {
          cmp = (a.ProductionYear ?? 0) - (b.ProductionYear ?? 0);
        } else if (sortBy.includes("sortname") || sortBy.includes("name")) {
          cmp = a.Name.localeCompare(b.Name, "zh-CN");
        } else {
          cmp = (a._dateCreated || "").localeCompare(b._dateCreated || "");
        }
        return sortOrder === "ascending" ? cmp : -cmp;
      });

      const total = list.length;
      const sliced = list.slice(startIndex, startIndex + limit).map(stripInternal);
      return sendJson(res, 200, { Items: sliced, TotalRecordCount: total });
    }

    // Shows/{id}/Seasons
    const seasonsMatch = p.match(/^\/Shows\/([^/]+)\/Seasons$/i);
    if (seasonsMatch && req.method === "GET") {
      const sid = seasonsMatch[1];
      const seasons = dataset.items.filter((i) => i.Type === "Season" && i.SeriesId === sid).map(stripInternal);
      return sendJson(res, 200, { Items: seasons, TotalRecordCount: seasons.length });
    }

    // Shows/{id}/Episodes
    const episodesMatch = p.match(/^\/Shows\/([^/]+)\/Episodes$/i);
    if (episodesMatch && req.method === "GET") {
      const sid = episodesMatch[1];
      const seasonId = urlObj.searchParams.get("SeasonId");
      let eps = dataset.items.filter((i) => i.Type === "Episode" && i.SeriesId === sid);
      if (seasonId) eps = eps.filter((i) => i.SeasonId === seasonId);
      eps.sort((a, b) => {
        const sa = a.ParentIndexNumber ?? 1;
        const sb = b.ParentIndexNumber ?? 1;
        if (sa !== sb) return sa - sb;
        return (a.IndexNumber ?? 0) - (b.IndexNumber ?? 0);
      });
      return sendJson(res, 200, { Items: eps.map(stripInternal), TotalRecordCount: eps.length });
    }

    // Items/{id}/Similar
    const similarMatch = p.match(/^\/Items\/([^/]+)\/Similar$/i);
    if (similarMatch && req.method === "GET") {
      const id = similarMatch[1];
      const current = dataset.items.find((i) => i.Id === id);
      const sim = dataset.items
        .filter((i) => i.Id !== id && i.Id !== current?.SeriesId && ["Movie", "Series"].includes(i.Type))
        .slice(0, 6)
        .map(stripInternal);
      return sendJson(res, 200, { Items: sim, TotalRecordCount: sim.length });
    }

    // Items/{id}/PlaybackInfo
    const playbackMatch = p.match(/^\/Items\/([^/]+)\/PlaybackInfo$/i);
    if (playbackMatch && req.method === "POST") {
      const id = playbackMatch[1];
      const item = dataset.items.find((i) => i.Id === id);
      if (!item || !item.MediaSources) {
        return sendJson(res, 404, { error: "MediaSources not found for item" });
      }
      const msidParam = urlObj.searchParams.get("MediaSourceId");
      const sources = msidParam
        ? item.MediaSources.filter((m) => m.Id === msidParam)
        : item.MediaSources;
      return sendJson(res, 200, {
        PlaySessionId: `play-session-${id}-001`,
        MediaSources: sources.length > 0 ? sources : item.MediaSources,
      });
    }

    // MediaSegments & IntroTimestamps
    const segMatch = p.match(/^\/(?:Items\/([^/]+)\/MediaSegments|MediaSegmentsApi\/([^/]+))$/i);
    if (segMatch && req.method === "GET") {
      return sendJson(res, 200, {
        Items: [
          { Id: "seg-intro", Type: "Intro", StartTicks: 0, EndTicks: 3 * TICKS_PER_SEC },
          { Id: "seg-outro", Type: "Outro", StartTicks: 9 * TICKS_PER_SEC, EndTicks: 12 * TICKS_PER_SEC },
        ],
      });
    }
    const introTsMatch = p.match(/^\/Episode\/([^/]+)\/IntroTimestamps$/i);
    if (introTsMatch && req.method === "GET") {
      return sendJson(res, 200, {
        IntroStart: 0,
        IntroEnd: 3,
        CreditsStart: 9,
        CreditsEnd: 12,
      });
    }

    // Emby Remote Subtitle Search & Download
    const remoteSubSearchMatch = p.match(/^\/Items\/([^/]+)\/RemoteSearch\/Subtitles\/([^/]+)$/i);
    if (remoteSubSearchMatch && req.method === "GET") {
      const itemId = remoteSubSearchMatch[1];
      const lang = decodeURIComponent(remoteSubSearchMatch[2] || "chi");
      const item = dataset.items.find((i) => i.Id === itemId);
      if (!item) return sendJson(res, 404, { error: "Item not found" });
      stats.remoteSubSearches = (stats.remoteSubSearches || 0) + 1;
      return sendJson(res, 200, [
        {
          Id: `emby-sub-${itemId}-${lang}-1`,
          Name: `[Emby远程] ${item.Name} 简繁特效.ass`,
          Format: "ass",
          Author: "NERV-SubGroup",
          Comment: "匹配 4K BDRip / Remux",
          CommunityRating: 9.8,
          DownloadCount: 1420,
          IsHashMatch: true,
          ThreeLetterISOLanguageName: lang.slice(0, 3) || "chi",
          ProviderName: "Emby OpenSubtitles Mock",
        },
        {
          Id: `emby-sub-${itemId}-${lang}-2`,
          Name: `[Emby远程] ${item.Name} 简体中文.srt`,
          Format: "srt",
          Author: "MockTranslator",
          Comment: "UTF-8 SRT",
          CommunityRating: 8.9,
          DownloadCount: 680,
          IsHashMatch: false,
          ThreeLetterISOLanguageName: lang.slice(0, 3) || "chi",
          ProviderName: "Podnapisi Mock",
        },
      ]);
    }

    if (remoteSubSearchMatch && req.method === "POST") {
      const itemId = remoteSubSearchMatch[1];
      const subtitleId = decodeURIComponent(remoteSubSearchMatch[2] || "");
      const item = dataset.items.find((i) => i.Id === itemId);
      if (!item) return sendJson(res, 404, { error: "Item not found" });
      stats.remoteSubDownloads = (stats.remoteSubDownloads || 0) + 1;

      const isSrt = subtitleId.endsWith("-2") || subtitleId.toLowerCase().includes("srt");
      const fmt = isSrt ? "srt" : "ass";
      const ms = item.MediaSources?.[0];
      if (ms && Array.isArray(ms.MediaStreams)) {
        const tag = `[Emby远程:${subtitleId}]`;
        if (!ms.MediaStreams.some((s) => s.Title === tag)) {
          const nextIdx = ms.MediaStreams.reduce((mx, s) => Math.max(mx, Number(s.Index ?? 0)), 0) + 1;
          ms.MediaStreams.push({
            Index: nextIdx,
            Type: "Subtitle",
            Codec: fmt,
            Language: "chi",
            Title: tag,
            DisplayTitle: `远程下载字幕 (${fmt.toUpperCase()})`,
            IsExternal: true,
            DeliveryMethod: "External",
            DeliveryUrl: `/emby/Videos/${itemId}/${ms.Id}/Subtitles/${nextIdx}/Stream.${fmt}`,
          });
        }
      }

      if (urlObj.searchParams.get("mode") === "direct" || subtitleId.endsWith("-direct")) {
        const payload = fmt === "ass" ? MOCK_ASS_SUB : MOCK_SRT_SUB;
        res.writeHead(200, {
          "Content-Type": "text/plain; charset=utf-8",
          "Content-Length": Buffer.byteLength(payload),
        });
        return res.end(payload);
      }

      res.writeHead(204, {
        "Access-Control-Allow-Origin": "*",
      });
      return res.end();
    }

    // Stateful playback reporting
    if (
      (p === "/Sessions/Playing" ||
        p === "/Sessions/Playing/Progress" ||
        p === "/Sessions/Playing/Stopped") &&
      req.method === "POST"
    ) {
      const body = await readJsonBody(req);
      const itemId = body.ItemId;
      const ticks = Number(body.PositionTicks ?? 0);
      const item = dataset.items.find((i) => i.Id === itemId);
      if (item) {
        item.UserData = item.UserData || {};
        item.UserData.PlaybackPositionTicks = ticks;
        item.UserData.LastPlayedDate = new Date().toISOString();
        if (item.RunTimeTicks && item.RunTimeTicks > 0) {
          item.UserData.PlayedPercentage = Math.min(100, (ticks / item.RunTimeTicks) * 100);
        }
      }
      if (p === "/Sessions/Playing") stats.playingStart += 1;
      else if (p === "/Sessions/Playing/Progress") stats.playingProgress += 1;
      else stats.playingStopped += 1;
      return sendJson(res, 204, {});
    }

    // Stateful Favorite toggle
    const favMatch = p.match(/^\/Users\/([^/]+)\/FavoriteItems\/([^/]+)$/i);
    if (favMatch && (req.method === "POST" || req.method === "DELETE")) {
      const item = dataset.items.find((i) => i.Id === favMatch[2]);
      if (!item) return sendJson(res, 404, { error: "Item not found" });
      item.UserData = item.UserData || {};
      item.UserData.IsFavorite = req.method === "POST";
      stats.favoriteToggles += 1;
      return sendJson(res, 200, item.UserData);
    }

    // Stateful Played toggle
    const playedMatch = p.match(/^\/Users\/([^/]+)\/PlayedItems\/([^/]+)$/i);
    if (playedMatch && (req.method === "POST" || req.method === "DELETE")) {
      const item = dataset.items.find((i) => i.Id === playedMatch[2]);
      if (!item) return sendJson(res, 404, { error: "Item not found" });
      item.UserData = item.UserData || {};
      item.UserData.Played = req.method === "POST";
      if (item.UserData.Played) {
        item.UserData.PlaybackPositionTicks = 0;
        item.UserData.LastPlayedDate = new Date().toISOString();
      }
      stats.playedToggles += 1;
      return sendJson(res, 200, item.UserData);
    }

    return sendJson(res, 404, { error: `Unhandled mock Emby route: ${req.method} ${p}` });
  });
}

function createCdnServer(stats) {
  const virtualSubs = {
    "os_mock_sub.srt": { content: Buffer.from(MOCK_SRT_SUB, "utf8"), contentType: "text/plain; charset=utf-8" },
    "os_mock_sub.ass": { content: Buffer.from(MOCK_ASS_SUB, "utf8"), contentType: "text/plain; charset=utf-8" },
  };

  return http.createServer((req, res) => {
    const urlObj = new URL(req.url || "/", "http://127.0.0.1");

    if ((urlObj.pathname === "/__stats" || urlObj.pathname === "/__mock/stats") && req.method === "GET") {
      return sendJson(res, 200, stats);
    }

    // STRICT header-stripping check: CDN rejects any Emby/OpenSubtitles auth header leak with 403!
    if (
      req.headers["x-emby-token"] ||
      req.headers["x-emby-authorization"] ||
      req.headers["api-key"] ||
      req.headers["x-api-key"] ||
      req.headers["authorization"]
    ) {
      stats.cdnRejectedAuthLeak += 1;
      return sendJson(res, 403, {
        error: "Forbidden: CDN received leaked auth/API-key header",
      });
    }

    if (urlObj.searchParams.get("sig") !== "mock-valid") {
      return sendJson(res, 403, { error: "Forbidden: invalid CDN signature" });
    }

    const match = urlObj.pathname.match(/^\/cdn\/([a-zA-Z0-9_.-]+)$/);
    if (!match) {
      return sendJson(res, 404, { error: "CDN file not found" });
    }

    const virtualSub = virtualSubs[match[1]];
    if (virtualSub) {
      stats.cdnHits += 1;
      res.writeHead(200, {
        "Content-Type": virtualSub.contentType,
        "Content-Length": virtualSub.content.length,
      });
      if (req.method === "HEAD") return res.end();
      return res.end(virtualSub.content);
    }

    const filePath = path.join(FIXTURES_DIR, match[1]);
    if (!fs.existsSync(filePath)) {
      return sendJson(res, 404, { error: "CDN fixture file missing" });
    }

    const stat = fs.statSync(filePath);
    const total = stat.size;
    const contentType = match[1].endsWith(".mp4")
      ? "video/mp4"
      : match[1].endsWith(".ass") || match[1].endsWith(".ssa") || match[1].endsWith(".srt")
        ? "text/plain; charset=utf-8"
        : "video/x-matroska";
    stats.cdnHits += 1;

    const throttleKbps = Number(urlObj.searchParams.get("throttle_kbps") || 0);
    const streamRange = (start, end) => {
      if (!Number.isFinite(throttleKbps) || throttleKbps <= 0) {
        return fs.createReadStream(filePath, { start, end }).pipe(res);
      }
      const bytesPerSec = Math.max(8 * 1024, throttleKbps * 1024);
      const chunkBytes = Math.max(4096, Math.min(32768, Math.round(bytesPerSec / 20)));
      const delayMs = Math.max(10, Math.round((chunkBytes / bytesPerSec) * 1000));
      const rs = fs.createReadStream(filePath, { start, end, highWaterMark: chunkBytes });
      let closed = false;
      res.on("close", () => {
        closed = true;
        rs.destroy();
      });
      rs.on("data", (chunk) => {
        if (closed) return;
        rs.pause();
        const canContinue = res.write(chunk);
        const resumeLater = () => {
          if (!closed) rs.resume();
        };
        if (canContinue) {
          setTimeout(resumeLater, delayMs);
        } else {
          res.once("drain", () => setTimeout(resumeLater, delayMs));
        }
      });
      rs.on("end", () => {
        if (!closed) res.end();
      });
      rs.on("error", () => {
        if (!closed) res.destroy();
      });
    };

    const rangeHeader = req.headers["range"];
    if (rangeHeader && /^bytes=\d*-\d*$/.test(rangeHeader)) {
      const [startStr, endStr] = rangeHeader.replace("bytes=", "").split("-");
      const start = startStr ? Number(startStr) : 0;
      const end = endStr ? Math.min(Number(endStr), total - 1) : total - 1;
      if (start > end || start >= total) {
        res.writeHead(416, { "Content-Range": `bytes */${total}` });
        return res.end();
      }
      const chunkLen = end - start + 1;
      stats.rangeRequests += 1;
      if (req.method !== "HEAD") {
        stats.rangeBytes += chunkLen;
        stats.totalBytesServed += chunkLen;
      }
      res.writeHead(206, {
        "Content-Type": contentType,
        "Content-Length": chunkLen,
        "Content-Range": `bytes ${start}-${end}/${total}`,
        "Accept-Ranges": "bytes",
      });
      if (req.method === "HEAD") return res.end();
      return streamRange(start, end);
    }

    if (req.method !== "HEAD") {
      stats.totalBytesServed += total;
    }
    res.writeHead(200, {
      "Content-Type": contentType,
      "Content-Length": total,
      "Accept-Ranges": "bytes",
    });
    if (req.method === "HEAD") return res.end();
    return streamRange(0, total - 1);
  });
}

function escapeXml(str) {
  return String(str)
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&apos;");
}

function normalizeDavPath(pathname) {
  let decoded = pathname;
  try {
    decoded = decodeURIComponent(pathname);
  } catch {
    // keep raw
  }
  let clean = decoded.replace(/\/+/g, "/");
  if (clean.length > 1 && clean.endsWith("/")) {
    clean = clean.slice(0, -1);
  }
  return clean || "/";
}

function checkBasicAuth(req, expectedUser, expectedPass) {
  const header = req.headers["authorization"];
  if (typeof header !== "string" || !header.toLowerCase().startsWith("basic ")) {
    return false;
  }
  const b64 = header.slice(6).trim();
  let decoded = "";
  try {
    decoded = Buffer.from(b64, "base64").toString("utf8");
  } catch {
    return false;
  }
  const colonIdx = decoded.indexOf(":");
  if (colonIdx < 0) return false;
  const u = decoded.slice(0, colonIdx);
  const p = decoded.slice(colonIdx + 1);
  return u === expectedUser && p === expectedPass;
}

function createServicesServer(getCdnBaseUrl, stats) {
  // In-memory WebDAV state
  const davDirs = new Set([MOCK_WEBDAV.basePath]);
  const davFiles = new Map(); // path -> { data: Buffer, contentType: string, lastModified: string }

  // In-memory Trakt state
  const traktDeviceCodes = new Map(); // code -> { polls: number, createdAt: number }
  const traktAccessTokens = new Set([MOCK_TRAKT.accessToken]);
  const traktRefreshTokens = new Set([MOCK_TRAKT.refreshToken]);
  let traktTokenSeq = 1;
  const traktScrobbles = [];
  const traktHistorySyncs = [];

  const isValidOpenSubtitlesKey = (req) => {
    const key = req.headers["api-key"];
    if (typeof key !== "string") return false;
    const trimmed = key.trim();
    return trimmed.length > 0 && trimmed !== "invalid" && trimmed !== "bad-key";
  };

  const isValidTraktAuth = (req) => {
    const auth = req.headers["authorization"];
    const apiKey = req.headers["trakt-api-key"];
    if (typeof auth !== "string" || !auth.toLowerCase().startsWith("bearer ")) return false;
    const tok = auth.slice(7).trim();
    if (!traktAccessTokens.has(tok)) return false;
    if (typeof apiKey !== "string" || !apiKey.trim()) return false;
    return true;
  };

  return http.createServer(async (req, res) => {
    const urlObj = new URL(req.url || "/", "http://127.0.0.1");
    const p = urlObj.pathname;

    if (req.method === "OPTIONS" && req.headers["access-control-request-method"]) {
      res.writeHead(204, {
        "Access-Control-Allow-Origin": "*",
        "Access-Control-Allow-Headers": "*",
        "Access-Control-Allow-Methods": "GET,POST,PUT,DELETE,HEAD,OPTIONS,MKCOL,PROPFIND",
      });
      return res.end();
    }

    // Stats / test inspection endpoints
    if (p === "/__mock/stats" && req.method === "GET") {
      return sendJson(res, 200, {
        ...stats,
        webdavFiles: [...davFiles.keys()],
        traktScrobblesCount: traktScrobbles.length,
        traktHistorySyncsCount: traktHistorySyncs.length,
        traktLastScrobble: traktScrobbles[traktScrobbles.length - 1] || null,
      });
    }
    if (p === "/__mock/reset" && req.method === "POST") {
      davDirs.clear();
      davDirs.add(MOCK_WEBDAV.basePath);
      davFiles.clear();
      traktDeviceCodes.clear();
      traktScrobbles.length = 0;
      traktHistorySyncs.length = 0;
      return sendJson(res, 200, { ok: true });
    }

    // ── 1. Mock OpenSubtitles REST API v1 ─────────────────────────────────
    if (p === "/mock-opensubtitles/api/v1/subtitles" && req.method === "GET") {
      if (!isValidOpenSubtitlesKey(req)) {
        stats.openSubtitles.authFailures += 1;
        return sendJson(res, 401, { message: "Missing or invalid Api-Key header" });
      }
      stats.openSubtitles.searches += 1;
      const query = (urlObj.searchParams.get("query") || "").trim();
      const languages = (urlObj.searchParams.get("languages") || "zh").trim();
      const label = query || "Mock Title";
      return sendJson(res, 200, {
        total_pages: 1,
        total_count: 2,
        per_page: 50,
        page: 1,
        data: [
          {
            id: "os-sub-9001",
            type: "subtitle",
            attributes: {
              subtitle_id: "9001",
              language: languages.split(",")[0] || "zh-cn",
              download_count: 2540,
              hearing_impaired: false,
              hd: true,
              fps: 23.976,
              votes: 42,
              ratings: 9.4,
              from_trusted: true,
              release: `${label}.2160p.UHD.BluRay.REMUX`,
              files: [
                {
                  file_id: 9001,
                  cd_number: 1,
                  file_name: `${label.replace(/[^A-Za-z0-9._-]+/g, ".") || "subtitle"}.zh-cn.srt`,
                },
              ],
            },
          },
          {
            id: "os-sub-9002",
            type: "subtitle",
            attributes: {
              subtitle_id: "9002",
              language: "zh-tw",
              download_count: 1180,
              hearing_impaired: true,
              hd: true,
              fps: 23.976,
              votes: 18,
              ratings: 8.8,
              from_trusted: false,
              release: `${label}.BDRip.ASS`,
              files: [
                {
                  file_id: 9002,
                  cd_number: 1,
                  file_name: `${label.replace(/[^A-Za-z0-9._-]+/g, ".") || "subtitle"}.zh-tw.ass`,
                },
              ],
            },
          },
        ],
      });
    }

    if (p === "/mock-opensubtitles/api/v1/download" && req.method === "POST") {
      if (!isValidOpenSubtitlesKey(req)) {
        stats.openSubtitles.authFailures += 1;
        return sendJson(res, 401, { message: "Missing or invalid Api-Key header" });
      }
      const body = await readJsonBody(req);
      const fileId = Number(body.file_id || 9001);
      const isAss = fileId === 9002;
      stats.openSubtitles.downloads += 1;
      const targetFile = isAss ? "os_mock_sub.ass" : "os_mock_sub.srt";
      return sendJson(res, 200, {
        link: `${getCdnBaseUrl()}/cdn/${targetFile}?sig=mock-valid`,
        file_name: isAss ? "mock.zh-tw.ass" : "mock.zh-cn.srt",
        requests: 1,
        remaining: 99,
        message: "Your remaining quota is 99 downloads.",
      });
    }

    // ── 2. Mock WebDAV Server (/dav/...) ──────────────────────────────────
    if (p === MOCK_WEBDAV.basePath || p.startsWith(`${MOCK_WEBDAV.basePath}/`)) {
      if (!checkBasicAuth(req, MOCK_WEBDAV.username, MOCK_WEBDAV.password)) {
        stats.webdav.authFailures += 1;
        res.writeHead(401, {
          "WWW-Authenticate": 'Basic realm="MockWebDAV"',
          "Content-Type": "text/plain; charset=utf-8",
        });
        return res.end("Unauthorized");
      }

      const davPath = normalizeDavPath(p);
      const parentDir = path.posix.dirname(davPath);

      if (req.method === "OPTIONS") {
        res.writeHead(200, {
          DAV: "1, 2",
          Allow: "OPTIONS, GET, HEAD, PUT, DELETE, MKCOL, PROPFIND",
          "Content-Length": 0,
        });
        return res.end();
      }

      if (req.method === "MKCOL") {
        stats.webdav.mkcol += 1;
        if (davDirs.has(davPath)) {
          res.writeHead(405, { "Content-Length": 0 });
          return res.end();
        }
        if (davFiles.has(davPath)) {
          res.writeHead(405, { "Content-Length": 0 });
          return res.end();
        }
        if (!davDirs.has(parentDir)) {
          res.writeHead(409, { "Content-Length": 0 });
          return res.end();
        }
        davDirs.add(davPath);
        res.writeHead(201, { "Content-Length": 0 });
        return res.end();
      }

      if (req.method === "PUT") {
        stats.webdav.put += 1;
        if (!davDirs.has(parentDir)) {
          res.writeHead(409, { "Content-Length": 0 });
          return res.end();
        }
        const rawBuf = await readRawBody(req);
        const existed = davFiles.has(davPath);
        davFiles.set(davPath, {
          data: rawBuf,
          contentType: req.headers["content-type"] || "application/octet-stream",
          lastModified: new Date().toUTCString(),
        });
        res.writeHead(existed ? 204 : 201, { "Content-Length": 0 });
        return res.end();
      }

      if (req.method === "GET" || req.method === "HEAD") {
        stats.webdav.get += 1;
        const entry = davFiles.get(davPath);
        if (!entry) {
          res.writeHead(404, { "Content-Length": 0 });
          return res.end();
        }
        res.writeHead(200, {
          "Content-Type": entry.contentType,
          "Content-Length": entry.data.length,
          "Last-Modified": entry.lastModified,
        });
        if (req.method === "HEAD") return res.end();
        return res.end(entry.data);
      }

      if (req.method === "DELETE") {
        stats.webdav.delete += 1;
        if (davFiles.delete(davPath)) {
          res.writeHead(204, { "Content-Length": 0 });
          return res.end();
        }
        if (davPath !== MOCK_WEBDAV.basePath && davDirs.has(davPath)) {
          const prefix = `${davPath}/`;
          for (const f of [...davFiles.keys()]) {
            if (f.startsWith(prefix)) davFiles.delete(f);
          }
          for (const d of [...davDirs]) {
            if (d === davPath || d.startsWith(prefix)) davDirs.delete(d);
          }
          res.writeHead(204, { "Content-Length": 0 });
          return res.end();
        }
        res.writeHead(404, { "Content-Length": 0 });
        return res.end();
      }

      if (req.method === "PROPFIND") {
        stats.webdav.propfind += 1;
        const depth = String(req.headers["depth"] ?? "1").trim();
        const isDir = davDirs.has(davPath);
        const fileEntry = davFiles.get(davPath);
        if (!isDir && !fileEntry) {
          res.writeHead(404, { "Content-Length": 0 });
          return res.end();
        }

        const responses = [];
        const pushDirResponse = (dirPath) => {
          const name = path.posix.basename(dirPath) || "dav";
          const href = dirPath.endsWith("/") ? dirPath : `${dirPath}/`;
          responses.push(`  <D:response>
    <D:href>${escapeXml(href)}</D:href>
    <D:propstat>
      <D:prop>
        <D:displayname>${escapeXml(name)}</D:displayname>
        <D:resourcetype><D:collection/></D:resourcetype>
        <D:getlastmodified>${escapeXml(new Date().toUTCString())}</D:getlastmodified>
      </D:prop>
      <D:status>HTTP/1.1 200 OK</D:status>
    </D:propstat>
  </D:response>`);
        };
        const pushFileResponse = (filePath, meta) => {
          const name = path.posix.basename(filePath);
          responses.push(`  <D:response>
    <D:href>${escapeXml(filePath)}</D:href>
    <D:propstat>
      <D:prop>
        <D:displayname>${escapeXml(name)}</D:displayname>
        <D:resourcetype/>
        <D:getcontentlength>${meta.data.length}</D:getcontentlength>
        <D:getlastmodified>${escapeXml(meta.lastModified)}</D:getlastmodified>
      </D:prop>
      <D:status>HTTP/1.1 200 OK</D:status>
    </D:propstat>
  </D:response>`);
        };

        if (isDir) {
          pushDirResponse(davPath);
          if (depth !== "0") {
            for (const d of davDirs) {
              if (d !== davPath && path.posix.dirname(d) === davPath) {
                pushDirResponse(d);
              }
            }
            for (const [f, meta] of davFiles.entries()) {
              if (path.posix.dirname(f) === davPath) {
                pushFileResponse(f, meta);
              }
            }
          }
        } else if (fileEntry) {
          pushFileResponse(davPath, fileEntry);
        }

        const xml = `<?xml version="1.0" encoding="utf-8"?>
<D:multistatus xmlns:D="DAV:">
${responses.join("\n")}
</D:multistatus>`;
        const xmlBuf = Buffer.from(xml, "utf8");
        res.writeHead(207, {
          "Content-Type": "application/xml; charset=utf-8",
          "Content-Length": xmlBuf.length,
        });
        return res.end(xmlBuf);
      }

      res.writeHead(405, { "Content-Length": 0 });
      return res.end();
    }

    // ── 3. Mock Trakt API (/mock-trakt/...) ───────────────────────────────
    if (p.startsWith("/mock-trakt/")) {
      const tp = p.slice("/mock-trakt".length);

      if (tp === "/oauth/device/code" && req.method === "POST") {
        const body = await readJsonBody(req);
        if (!body.client_id) {
          return sendJson(res, 400, { error: "invalid_client" });
        }
        const deviceCode = `mock-trakt-dev-${traktTokenSeq++}`;
        traktDeviceCodes.set(deviceCode, { polls: 0, createdAt: Date.now() });
        stats.trakt.deviceCodeRequests += 1;
        return sendJson(res, 200, {
          device_code: deviceCode,
          user_code: "NERV-2026",
          verification_url: "https://trakt.tv/activate",
          expires_in: 600,
          interval: 1,
        });
      }

      if (tp === "/oauth/device/token" && req.method === "POST") {
        const body = await readJsonBody(req);
        if (!body.client_id || !body.client_secret) {
          return sendJson(res, 401, { error: "invalid_client" });
        }
        if (body.client_secret === "wrong") {
          return sendJson(res, 401, { error: "invalid_client" });
        }
        const rec = traktDeviceCodes.get(body.code);
        if (!rec && body.code !== "mock-instant-code") {
          return sendJson(res, 404, { error: "invalid_device_code" });
        }
        if (rec) {
          rec.polls += 1;
          stats.trakt.deviceTokenPolls += 1;
          if (rec.polls === 1 && body.instant !== true) {
            return sendJson(res, 400, { error: "authorization_pending" });
          }
        }
        return sendJson(res, 200, {
          access_token: MOCK_TRAKT.accessToken,
          token_type: "Bearer",
          expires_in: 7776000,
          refresh_token: MOCK_TRAKT.refreshToken,
          scope: "public",
          created_at: Math.floor(Date.now() / 1000),
        });
      }

      if (tp === "/oauth/token" && req.method === "POST") {
        const body = await readJsonBody(req);
        if (body.grant_type !== "refresh_token") {
          return sendJson(res, 400, { error: "unsupported_grant_type" });
        }
        if (!body.client_id || !body.client_secret || !traktRefreshTokens.has(body.refresh_token)) {
          return sendJson(res, 401, { error: "invalid_grant" });
        }
        const nextAccess = `mock-trakt-access-token-r${traktTokenSeq}`;
        const nextRefresh = `mock-trakt-refresh-token-r${traktTokenSeq}`;
        traktTokenSeq += 1;
        traktAccessTokens.add(nextAccess);
        traktRefreshTokens.add(nextRefresh);
        stats.trakt.tokenRefreshes += 1;
        return sendJson(res, 200, {
          access_token: nextAccess,
          token_type: "Bearer",
          expires_in: 7776000,
          refresh_token: nextRefresh,
          scope: "public",
          created_at: Math.floor(Date.now() / 1000),
        });
      }

      if ((tp === "/users/me" || tp === "/users/settings") && req.method === "GET") {
        if (!isValidTraktAuth(req)) {
          return sendJson(res, 401, { error: "Unauthorized" });
        }
        const userObj = {
          username: MOCK_TRAKT.username,
          private: false,
          name: "Ikari Shinji",
          vip: true,
          ids: { slug: MOCK_TRAKT.username },
        };
        return sendJson(res, 200, tp === "/users/settings" ? { user: userObj } : userObj);
      }

      const scrobbleMatch = tp.match(/^\/scrobble\/(start|pause|stop)$/);
      if (scrobbleMatch && req.method === "POST") {
        if (!isValidTraktAuth(req)) {
          return sendJson(res, 401, { error: "Unauthorized" });
        }
        const body = await readJsonBody(req);
        const action = scrobbleMatch[1];
        const entry = { action, body, ts: Date.now() };
        traktScrobbles.push(entry);
        stats.trakt.scrobbles += 1;
        return sendJson(res, 201, {
          id: Date.now(),
          action,
          progress: body.progress ?? 0,
          movie: body.movie,
          episode: body.episode,
        });
      }

      if (tp === "/sync/history" && req.method === "POST") {
        if (!isValidTraktAuth(req)) {
          return sendJson(res, 401, { error: "Unauthorized" });
        }
        const body = await readJsonBody(req);
        const movies = Array.isArray(body.movies) ? body.movies.length : 0;
        const episodes = Array.isArray(body.episodes) ? body.episodes.length : 0;
        traktHistorySyncs.push({ movies, episodes, body, ts: Date.now() });
        stats.trakt.historySyncs += 1;
        return sendJson(res, 201, {
          added: { movies, episodes },
          not_found: { movies: [], shows: [], seasons: [], episodes: [] },
        });
      }

      return sendJson(res, 404, { error: `Unhandled Mock Trakt route: ${req.method} ${tp}` });
    }

    return sendJson(res, 404, { error: `Unhandled Mock Services route: ${req.method} ${p}` });
  });
}

function createDanDanPlayServer() {
  const animeCatalog = [
    {
      animeId: 1001,
      animeTitle: "新世纪福音战士：终极测试篇",
      typeDescription: "TV动画",
      episodes: [
        { episodeId: 100101, episodeTitle: "第1话 初号机出击" },
        { episodeId: 100102, episodeTitle: "第2话 朗基努斯之枪" },
      ],
    },
  ];
  const comments = [
    { cid: 1, p: "1.50,1,16777215,1", m: "测试滚动弹幕" },
    { cid: 2, p: "2.50,5,16711680,2", m: "顶部测试" },
    { cid: 3, p: "4.00,4,65280,3", m: "底部测试" },
    { cid: 4, p: "5.50,1,65535,4", m: "NERV-Cinema 弹幕系统联调通过" },
  ];

  return http.createServer((req, res) => {
    const urlObj = new URL(req.url || "/", "http://127.0.0.1");
    const p = urlObj.pathname;

    if (p === "/api/v2/search/anime") {
      const kw = (urlObj.searchParams.get("keyword") || "").toLowerCase();
      const matched = animeCatalog.filter((a) => !kw || a.animeTitle.toLowerCase().includes(kw) || kw.includes("eva") || kw.includes("新世纪"));
      return sendJson(res, 200, {
        errorCode: 0,
        success: true,
        animes: matched.length > 0 ? matched : animeCatalog,
      });
    }
    if (p === "/api/v2/search/episodes") {
      return sendJson(res, 200, {
        errorCode: 0,
        success: true,
        animes: animeCatalog,
      });
    }
    const bangumiMatch = p.match(/^\/api\/v2\/bangumi\/(\d+)$/);
    if (bangumiMatch) {
      const id = Number(bangumiMatch[1]);
      const found = animeCatalog.find((a) => a.animeId === id) || animeCatalog[0];
      return sendJson(res, 200, {
        errorCode: 0,
        success: true,
        bangumi: found,
      });
    }
    const commentMatch = p.match(/^\/api\/v2\/comment\/(\d+)$/);
    if (commentMatch) {
      return sendJson(res, 200, {
        count: comments.length,
        comments,
      });
    }
    return sendJson(res, 404, { error: `Unhandled DanDanPlay mock route: ${p}` });
  });
}

function listenServer(server, port = 0, host = "127.0.0.1") {
  return new Promise((resolve, reject) => {
    server.once("error", reject);
    server.listen(port, host, () => {
      const addr = server.address();
      resolve(typeof addr === "object" && addr ? addr.port : port);
    });
  });
}

const REQUIRED_FIXTURE_FILES = [
  "anime_ep01.mkv",
  "movie_4k_mock.mp4",
  "external_zh.srt",
  "external_sec.ass",
  "danmaku_sample.xml",
  "lib_anime.png",
  "lib_movies.png",
  "lib_boxset.png",
  "lib_tv.png",
  "lib_doc.png",
  "poster_anime.png",
  "poster_movie.png",
  "poster_boxset.png",
  "poster_scifi.png",
  "poster_tv.png",
  "backdrop_anime.png",
  "backdrop_movie.png",
  "backdrop_scifi.png",
  "backdrop_tv.png",
  "person_director.png",
  "person_va.png",
  "logo_eva.png",
  "logo_bladerunner.png",
];

function ensureFixturesFast() {
  const allPresent = REQUIRED_FIXTURE_FILES.every((f) =>
    fs.existsSync(path.join(FIXTURES_DIR, f))
  );
  if (!allPresent) {
    ensureFixtures({ quiet: true });
  }
}

export async function startMockEmbyCluster({
  portA = 0,
  portB = 0,
  cdnPort = 0,
  ddpPort = 0,
  servicesPort = 0,
  serverALibs = Number(process.env.NERV_MOCK_SERVER_A_LIBS || 0),
  host = "127.0.0.1",
} = {}) {
  ensureFixturesFast();

  const statsA = { apiCalls: 0, redirects: 0, trickplayHits: 0, bifHits: 0, playingStart: 0, playingProgress: 0, playingStopped: 0, favoriteToggles: 0, playedToggles: 0, remoteSubSearches: 0, remoteSubDownloads: 0, cdnHits: 0, cdnRejectedAuthLeak: 0 };
  const statsB = { apiCalls: 0, redirects: 0, trickplayHits: 0, bifHits: 0, playingStart: 0, playingProgress: 0, playingStopped: 0, favoriteToggles: 0, playedToggles: 0, remoteSubSearches: 0, remoteSubDownloads: 0, cdnHits: 0, cdnRejectedAuthLeak: 0 };
  const cdnStats = { cdnHits: 0, cdnRejectedAuthLeak: 0, rangeRequests: 0, rangeBytes: 0, totalBytesServed: 0 };
  const serviceStats = {
    openSubtitles: { searches: 0, downloads: 0, authFailures: 0 },
    webdav: { propfind: 0, mkcol: 0, put: 0, get: 0, delete: 0, authFailures: 0 },
    trakt: { deviceCodeRequests: 0, deviceTokenPolls: 0, tokenRefreshes: 0, scrobbles: 0, historySyncs: 0 },
  };

  let cdnBaseUrl = "";
  const cdnServer = createCdnServer(cdnStats);
  const actualCdnPort = await listenServer(cdnServer, cdnPort, host);
  cdnBaseUrl = `http://${host}:${actualCdnPort}`;

  const datasetA = createServerADataset(serverALibs);
  const datasetB = createServerBDataset();
  const serverA = createEmbyServerHandler(datasetA, () => cdnBaseUrl, statsA, cdnStats);
  const serverB = createEmbyServerHandler(datasetB, () => cdnBaseUrl, statsB, cdnStats);
  const ddpServer = createDanDanPlayServer();
  const servicesServer = createServicesServer(() => cdnBaseUrl, serviceStats);

  const actualPortA = await listenServer(serverA, portA, host);
  const actualPortB = await listenServer(serverB, portB, host);
  const actualDdpPort = await listenServer(ddpServer, ddpPort, host);
  const actualServicesPort = await listenServer(servicesServer, servicesPort, host);

  const servicesBaseUrl = `http://${host}:${actualServicesPort}`;

  const info = {
    serverAUrl: `http://${host}:${actualPortA}`,
    serverBUrl: `http://${host}:${actualPortB}`,
    cdnUrl: cdnBaseUrl,
    dandanplayUrl: `http://${host}:${actualDdpPort}`,
    servicesUrl: servicesBaseUrl,
    openSubtitlesUrl: `${servicesBaseUrl}/mock-opensubtitles/api/v1`,
    webdavUrl: `${servicesBaseUrl}${MOCK_WEBDAV.basePath}`,
    traktUrl: `${servicesBaseUrl}/mock-trakt`,
    fixturesDir: FIXTURES_DIR,
    user: { username: MOCK_USER.username, userId: MOCK_USER.userId },
  };

  return {
    ...info,
    getStats: () => ({ serverA: statsA, serverB: statsB, cdn: cdnStats, ...serviceStats }),
    close: async () => {
      await Promise.all([
        new Promise((r) => serverA.close(r)),
        new Promise((r) => serverB.close(r)),
        new Promise((r) => cdnServer.close(r)),
        new Promise((r) => ddpServer.close(r)),
        new Promise((r) => servicesServer.close(r)),
      ]);
    },
  };
}

function parseArg(name, fallback = 0) {
  const prefix = `--${name}=`;
  const hit = process.argv.find((a) => a.startsWith(prefix));
  if (!hit) return fallback;
  const n = Number(hit.slice(prefix.length));
  return Number.isFinite(n) ? n : fallback;
}

if (process.argv[1] && path.resolve(process.argv[1]) === path.resolve(new URL(import.meta.url).pathname.replace(/^\/([A-Za-z]:)/, "$1"))) {
  const cluster = await startMockEmbyCluster({
    portA: parseArg("port-a", 0),
    portB: parseArg("port-b", 0),
    cdnPort: parseArg("cdn-port", 0),
    ddpPort: parseArg("ddp-port", 0),
    servicesPort: parseArg("services-port", 0),
    serverALibs: parseArg("server-a-libs", Number(process.env.NERV_MOCK_SERVER_A_LIBS || 0)),
  });
  console.log(
    JSON.stringify({
      serverAUrl: cluster.serverAUrl,
      serverBUrl: cluster.serverBUrl,
      cdnUrl: cluster.cdnUrl,
      dandanplayUrl: cluster.dandanplayUrl,
      servicesUrl: cluster.servicesUrl,
      openSubtitlesUrl: cluster.openSubtitlesUrl,
      webdavUrl: cluster.webdavUrl,
      traktUrl: cluster.traktUrl,
      fixturesDir: cluster.fixturesDir,
      user: cluster.user,
    })
  );
  const shutdown = async () => {
    await cluster.close();
    process.exit(0);
  };
  process.on("SIGINT", shutdown);
  process.on("SIGTERM", shutdown);
}
