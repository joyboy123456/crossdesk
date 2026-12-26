FROM jenkins/jenkins:2.580.3-lts-jdk21
RUN jenkins-plugin-cli --plugins workflow-job workflow-cps workflow-basic-steps workflow-durable-task-step workflow-multibranch pipeline-stage-step pipeline-stage-view
RUN jenkins-plugin-cli --plugins localization-zh-cn:398.vb_4e2d2684276 locale:655.v64b_c7da_95d92
