using System.Net;
using System.Net.Sockets;
using System.Net.WebSockets;
using System.Text;
using OpenWatchParty.Plugin.Configuration;
using Xunit;

namespace OpenWatchParty.Plugin.Tests;

public sealed class DiagnosticsHealthTests
{
    [Theory]
    [InlineData("{\"status\":\"ok\",\"version\":\"0.8.0\",\"protocol_version\":1}", "pass", null, "Session 0.8.0, protocol 1")]
    [InlineData("{\"version\":1,\"protocol_version\":1}", "pass", null, "Session unknown, protocol 1")]
    [InlineData("{\"version\":\"0.8.0\",\"protocol_version\":\"1\"}", "fail", "PROTOCOL_VERSION", "Session protocol is incompatible")]
    [InlineData("{\"version\":\"0.8.0\",\"protocol_version\":3000000000}", "fail", "PROTOCOL_VERSION", "Session protocol is incompatible")]
    public async Task HealthBodyOfAnyShapeIsReportedAsACheck(string body, string status, string? code, string summary)
    {
        var check = await RunAgainst(body);

        Assert.Equal(status, check.Status);
        Assert.Equal(code, check.Code);
        Assert.Equal(summary, check.Summary);
    }

    private const string Limits = "\"participants_per_room\":8,\"queue_items\":50,\"rooms\":30,\"rooms_per_user\":2,\"idle_timeout_minutes\":60";

    private static string Health(string limits, int protocol = 1) =>
        $"{{\"version\":\"1.0.0\",\"protocol_version\":{protocol},\"limits\":{limits}}}";

    [Fact]
    public async Task RoomLimitsFollowTheSessionCheckWithoutChangingTheOverallStatus()
    {
        var result = await RunAll(Health("{" + Limits + "}"));
        var without = await RunAll("{\"version\":\"1.0.0\",\"protocol_version\":1}");

        var ids = result.Checks.Select(check => check.Id).ToList();
        Assert.Equal(ids.IndexOf("session_http") + 1, ids.IndexOf("room_limits"));
        var check = result.Checks.Single(item => item.Id == "room_limits");
        Assert.Equal("pass", check.Status);
        Assert.Null(check.Code);
        Assert.Equal("Room limits: participants 8, queue 50, rooms 30, per user 2, idle minutes 60", check.Summary);
        Assert.Equal(without.OverallStatus, result.OverallStatus);
        Assert.DoesNotContain(without.Checks, item => item.Id == "room_limits");
    }

    [Theory]
    [InlineData("null")]
    [InlineData("[]")]
    [InlineData("{}")]
    [InlineData("{\"participants_per_room\":20,\"queue_items\":20,\"rooms\":0,\"rooms_per_user\":0}")]
    [InlineData("{\"participants_per_room\":\"20\",\"queue_items\":20,\"rooms\":0,\"rooms_per_user\":0,\"idle_timeout_minutes\":0}")]
    [InlineData("{\"participants_per_room\":20,\"queue_items\":2.5,\"rooms\":0,\"rooms_per_user\":0,\"idle_timeout_minutes\":0}")]
    [InlineData("{\"participants_per_room\":20,\"queue_items\":20,\"rooms\":-1,\"rooms_per_user\":0,\"idle_timeout_minutes\":0}")]
    [InlineData("{\"participants_per_room\":0,\"queue_items\":20,\"rooms\":0,\"rooms_per_user\":0,\"idle_timeout_minutes\":0}")]
    public async Task MalformedRoomLimitsAreIgnored(string limits)
    {
        var result = await RunAll(Health(limits));

        Assert.Equal("pass", result.Checks.Single(check => check.Id == "session_http").Status);
        Assert.DoesNotContain(result.Checks, check => check.Id == "room_limits");
    }

    [Fact]
    public async Task RoomLimitsOfAnIncompatibleServerAreNotReported()
    {
        var result = await RunAll(Health("{" + Limits + "}", protocol: 2));

        Assert.DoesNotContain(result.Checks, check => check.Id == "room_limits");
    }

    [Fact]
    public async Task OversizedHealthBodyIsReportedAsUnreachable()
    {
        var check = await RunAgainst("{\"version\":\"" + new string('x', 70 * 1024) + "\",\"protocol_version\":1}");

        Assert.Equal("fail", check.Status);
        Assert.Equal("SESSION_UNREACHABLE", check.Code);
    }

    // Behind a proxy that sends only /ws to the session server, /health on the
    // same host belongs to another application (Jellyfin answers "Healthy").
    // The WebSocket the clients use tells whether the session server answers.
    [Theory]
    [InlineData("Healthy")]
    [InlineData("[]")]
    [InlineData("\"ok\"")]
    [InlineData("{\"status\":\"ok\"}")]
    public async Task ForeignHealthIsCheckedOnTheWebSocket(string body)
    {
        var check = await RunAgainst(body, SendText("{\"type\":\"client_hello\",\"client\":\"c\",\"payload\":{\"client_id\":\"c\"},\"ts\":1,\"server_ts\":1}"));

        Assert.Equal("pass", check.Status);
        Assert.Null(check.Code);
        Assert.Equal("Session server answers on the WebSocket; /health belongs to another service", check.Summary);
        Assert.NotNull(check.DurationMs);
    }

    [Fact]
    public async Task ForeignHealthAndARefusedWebSocketReportTheHandshake()
    {
        var check = await RunAgainst("Healthy", context =>
        {
            context.Response.StatusCode = 403;
            context.Response.Close();
            return Task.CompletedTask;
        });

        Assert.Equal("fail", check.Status);
        Assert.Equal("SESSION_WEBSOCKET", check.Code);
        Assert.Equal("WebSocket handshake returned HTTP 403", check.Summary);
    }

    [Fact]
    public async Task ForeignHealthAndAnotherWebSocketServerAreNotASessionServer()
    {
        var check = await RunAgainst("Healthy", SendText("{\"type\":\"welcome\"}"));

        Assert.Equal("fail", check.Status);
        Assert.Equal("SESSION_NOT_OWP", check.Code);
        Assert.Equal("The session destination is not a WatchTogether session server", check.Summary);
    }

    // A proxy that routes only /ws to the session server often answers
    // /health with an error: the WebSocket still tells.
    [Fact]
    public async Task FailedHealthWithAWorkingWebSocketPasses()
    {
        var check = await RunAgainst("Not Found", SendText("{\"type\":\"client_hello\",\"client\":\"c\",\"payload\":{\"client_id\":\"c\"},\"ts\":1,\"server_ts\":1}"), 404);

        Assert.Equal("pass", check.Status);
        Assert.Null(check.Code);
        Assert.Equal("Session server answers on the WebSocket; /health belongs to another service", check.Summary);
    }

    [Fact]
    public async Task FailedHealthWithoutAWebSocketReportsTheHttpStatus()
    {
        var check = await RunAgainst("Not Found", status: 404);

        Assert.Equal("fail", check.Status);
        Assert.Equal("SESSION_HTTP", check.Code);
        Assert.Equal("Session server returned HTTP 404", check.Summary);
    }

    // A WebSocket that sends one text message and waits for the client to close.
    private static Func<HttpListenerContext, Task> SendText(string message) => async context =>
    {
        var accepted = await context.AcceptWebSocketAsync(null);
        var socket = accepted.WebSocket;
        await socket.SendAsync(Encoding.UTF8.GetBytes(message), WebSocketMessageType.Text, true, CancellationToken.None);
        try
        {
            await socket.ReceiveAsync(new byte[256], CancellationToken.None);
            await socket.CloseOutputAsync(WebSocketCloseStatus.NormalClosure, null, CancellationToken.None);
        }
        catch (WebSocketException)
        {
            // The client may leave without a closing handshake.
        }
    };

    // Serves /health (and /ws when given) on a loopback port and runs the
    // diagnostics against it, as the configuration page's "Run diagnostics" does.
    private static async Task<DiagnosticCheck> RunAgainst(string body, Func<HttpListenerContext, Task>? webSocket = null, int status = 200)
    {
        var result = await RunAll(body, webSocket, status);
        return Assert.Single(result.Checks, check => check.Id == "session_http");
    }

    private static async Task<DiagnosticsResponse> RunAll(string body, Func<HttpListenerContext, Task>? webSocket = null, int status = 200)
    {
        var port = FreePort();
        using var listener = new HttpListener();
        listener.Prefixes.Add($"http://127.0.0.1:{port}/");
        listener.Start();
        var handlers = new List<Task>();
        var serve = Task.Run(async () =>
        {
            while (listener.IsListening)
            {
                HttpListenerContext context;
                try
                {
                    context = await listener.GetContextAsync();
                }
                catch (Exception error) when (error is HttpListenerException or ObjectDisposedException)
                {
                    return;
                }
                handlers.Add(context.Request.Url?.AbsolutePath == "/ws" && webSocket != null
                    ? webSocket(context)
                    : ServeHealth(context, body, status));
            }
        });
        var configuration = new PluginConfiguration
        {
            JwtSecret = "B0vLhmX5ZY1mQ4NfIYBcr8VWxOTQ02cbeQ9x7B3K4ow=",
            SessionServerUrl = $"ws://127.0.0.1:{port}/ws"
        };

        var result = await new OpenWatchPartyDiagnosticsService().RunAsync(
            configuration, "12.0.0", new InjectionDiagnostics().Snapshot(), "http://localhost", CancellationToken.None);
        await Task.WhenAll(handlers.ToArray());
        listener.Stop();
        await serve;

        return result;
    }

    private static async Task ServeHealth(HttpListenerContext context, string body, int status)
    {
        var bytes = Encoding.UTF8.GetBytes(body);
        context.Response.StatusCode = status;
        context.Response.ContentType = body.StartsWith('{') || body.StartsWith('[') || body.StartsWith('"') ? "application/json" : "text/plain";
        try
        {
            await context.Response.OutputStream.WriteAsync(bytes);
            context.Response.Close();
        }
        catch (HttpListenerException)
        {
            // The client stops reading an oversized body.
        }
    }

    private static int FreePort()
    {
        var socket = new TcpListener(IPAddress.Loopback, 0);
        socket.Start();
        var port = ((IPEndPoint)socket.LocalEndpoint).Port;
        socket.Stop();
        return port;
    }
}
