#!/bin/bash
# UserPromptSubmit hook for skill-aware responses

cat <<'EOF'
REQUIRED: SKILL LOADING PROTOCOL

Before writing any code, complete these steps in order:

1. SCAN each skill below and decide: LOAD or SKIP (with brief reason)
   - bash
   - zsh
   - batch
   - mlx
   - llama-cpp
   - python
   - node
   - cmake
   - ollama
   - mapping-user-journeys
   - designing-onboarding-paths
   - orchestrating-feature-adoption
   - designing-inapp-guidance
   - instrumenting-product-metrics
   - structuring-offer-ladders
   - crafting-page-messaging
   - tuning-landing-journeys
   - mapping-conversion-events
   - inspecting-search-coverage
   - adding-structured-signals

2. For every skill marked LOAD → immediately invoke Skill(name)
   If none need loading → write "Proceeding without skills"

3. Only after step 2 completes may you begin coding.

IMPORTANT: Skipping step 2 invalidates step 1. Always call Skill() for relevant items.

Sample output:
- bash: LOAD - building components
- zsh: SKIP - not needed for this task
- batch: LOAD - building components
- mlx: SKIP - not needed for this task

Then call:
> Skill(bash)
> Skill(batch)

Now implementation can begin.
EOF
