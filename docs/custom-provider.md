# Custom model providers

In the owner app, open **Settings → Models → Custom provider**. Enter the provider's public HTTPS base URL (usually ending in `/v1`), its exact model ID, and an API key, then choose **Done**. Saving probes the model list with your key, but it does not send code or chat history. Reopen Settings and choose **Test connection** to check discovery again.

- The endpoint must support OpenAI-compatible **Chat Completions** (`POST /chat/completions`). A model can be entered manually if the endpoint doesn't implement `GET /models`.
- Use the base URL, not a full completion or models URL. EarCode sends the key as a bearer token. Native Anthropic Messages, OAuth, and vendor-specific signing schemes aren't automatically translated.
- A custom cloud endpoint isn't available to paired devices or through the local bridge. The first inference still uses the normal cloud-data confirmation when it hasn't been approved for that exact endpoint. Connection testing doesn't send project files.
- Select **Custom server** instead for a private/local compatible endpoint. Custom public endpoints accept only public DNS addresses over HTTPS, and don't follow redirects.
- Keys are session-only by default. **Remember the key on this device** uses the operating-system credential store.

The **NVIDIA NIM** shortcut fills the hosted base URL `https://integrate.api.nvidia.com/v1`. Enter the model ID and key from your NVIDIA account; saving and cloud confirmation follow the same rules as Custom provider. Use **Browse NVIDIA models** to find and copy the exact ID from the [official NVIDIA NIM LLM API reference](https://docs.api.nvidia.com/nim/reference/llm-apis).
