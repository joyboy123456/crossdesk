FROM jenkins/inbound-agent:jdk21
USER root
RUN apt-get update && apt-get install -y --no-install-recommends gh
USER jenkins
ENV GH_CONFIG_DIR=/home/jenkins/.config/gh GH_PROMPT_DISABLED=1 GH_NO_UPDATE_NOTIFIER=1
ENTRYPOINT ["sh", "-ec", "until test -s /publish-auth/agent; do sleep 2; done; exec java -jar /usr/share/jenkins/agent.jar -url http://controller:8080/ -webSocket -name windows-publisher -secret @/publish-auth/agent -workDir /home/jenkins"]
