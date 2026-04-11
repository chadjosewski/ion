# Strategy & Monetization

## When to use
When framing the role of Llama Manager in a broader product or revenue strategy — positioning relative to Traveller AI, understanding the user value chain, and identifying where paid or premium tiers could attach.

## Patterns

**Llama Manager as infrastructure layer for Traveller AI**
Llama Manager's primary strategic role is enabling Traveller AI to run inference locally. The conversion funnel terminates at a successful `POST /v1/chat/completions` — anything that blocks that endpoint blocks Traveller AI revenue. Treat server uptime and API response time as product-level SLOs, not just ops metrics.

**Local inference as the differentiating value proposition**
Users choose Llama Manager specifically to avoid cloud inference costs and privacy exposure. Messaging and feature prioritization should reinforce this: fast setup, no API keys, full GPU utilization. Features that add cloud dependencies (remote model repos requiring auth, telemetry) undercut the core value proposition.

**Power-user path as upsell surface**
Users running 70B–120B models on unified memory hardware (128GB+) represent a high-commitment segment. Preset management, systemd/LaunchAgent auto-start, and multi-model workflows are natural premium attachment points — these users will pay for reliability and first-class support.

## Pitfalls
- Monetizing the inference path (metering tokens, requiring accounts) conflicts directly with the local-first premise. Any monetization should attach to tooling, support, or client features — not the inference API itself.
- Windows support currently lags macOS and Linux (12 menu options vs 13, no auto-start). Closing this gap expands the addressable market before investing in growth campaigns targeted at Windows users.