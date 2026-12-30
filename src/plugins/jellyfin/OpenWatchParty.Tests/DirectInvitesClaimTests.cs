using System.IdentityModel.Tokens.Jwt;
using System.Text.Json;
using Microsoft.IdentityModel.Tokens;
using OpenWatchParty.Plugin.Configuration;
using OpenWatchParty.Plugin.Controllers;
using Xunit;

namespace OpenWatchParty.Plugin.Tests;

/// <summary>
/// Tests for the direct_invites claim the session server reads from session tokens.
/// </summary>
public sealed class DirectInvitesClaimTests : IDisposable
{
    private const string ValidSecret = "B0vLhmX5ZY1mQ4NfIYBcr8VWxOTQ02cbeQ9x7B3K4ow=";

    private readonly string _keyDirectory = Path.Combine(Path.GetTempPath(), $"owp-invites-{Guid.NewGuid():N}");

    public void Dispose()
    {
        if (Directory.Exists(_keyDirectory)) Directory.Delete(_keyDirectory, true);
    }

    [Theory]
    [InlineData(false, false)]
    [InlineData(false, true)]
    [InlineData(true, false)]
    [InlineData(true, true)]
    public void SessionTokens_CarryTheClaimOnlyWhenEnabled(bool rsa, bool enabled)
    {
        var token = Generate(rsa, enabled, null);

        using var payload = JsonDocument.Parse(Base64UrlEncoder.Decode(token.RawPayload));
        var present = payload.RootElement.TryGetProperty("direct_invites", out var claim);
        Assert.Equal(rsa ? "RS256" : "HS256", token.Header.Alg);
        Assert.Equal(enabled, present);
        if (enabled) Assert.Equal(JsonValueKind.True, claim.ValueKind);
    }

    [Theory]
    [InlineData(false)]
    [InlineData(true)]
    public void AdministratorTokens_NeverCarryTheClaim(bool rsa)
    {
        var token = Generate(rsa, true, OpenWatchPartyController.AdminTokenType);

        Assert.DoesNotContain(token.Claims, claim => claim.Type == "direct_invites");
    }

    private JwtSecurityToken Generate(bool rsa, bool enabled, string? tokenType)
    {
        var config = new PluginConfiguration { JwtSecret = ValidSecret, DirectInvitesEnabled = enabled };
        RsaSigningKeyStore? store = null;
        if (rsa)
        {
            store = new RsaSigningKeyStore(Path.Combine(_keyDirectory, "signing-key.json"));
            store.Activate(store.GetOrCreate().Jwk.kid);
        }

        return new JwtSecurityTokenHandler().ReadJwtToken(
            OpenWatchPartyController.GenerateJwtToken("user", "User", config, store, tokenType));
    }
}
