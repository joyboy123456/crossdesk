// Source snapshots are supplied over SSH, never from untrusted pull requests.
properties([disableConcurrentBuilds(), buildDiscarder(logRotator(numToKeepStr: '15')),
    parameters([booleanParam(name: 'PUBLISH', defaultValue: true,
        description: '将源码快照和 Windows 安装包公开发布到 GitHub Releases')])])
timeout(time: 45, unit: 'MINUTES') {
    node('windows-cross') {
        stage('获取源码') {
            deleteDir()
            sh '''
                cp /source/windows.tar.gz snapshot.tar.gz
                cp /source/base.txt base.txt
                sha256sum snapshot.tar.gz
                tar -xzf snapshot.tar.gz
            '''
        }
        stage('协议测试') {
            sh 'cargo test --locked -p lan-mouse-proto -p lan-mouse-ipc'
        }
        stage('Windows x64 编译打包') {
            sh 'bash scripts/package-windows.sh'
        }
        stage('归档构建产物') {
            dir('target/windows') {
                sh '''
                    sha256sum -c SHA256SUMS.txt
                    cp ../../snapshot.tar.gz "CrossDesk-windows-build-$BUILD_NUMBER-source.tar.gz"
                    cp ../../base.txt .
                    cp SHA256SUMS.txt SHA256SUMS-release.txt
                    sha256sum "CrossDesk-windows-build-$BUILD_NUMBER-source.tar.gz" >> SHA256SUMS-release.txt
                '''
                archiveArtifacts artifacts: 'CrossDesk-Setup-x86_64.exe,*.zip,*.tar.gz,SHA256SUMS*.txt', fingerprint: true
                if (params.PUBLISH != false) {
                    stash name: 'release', includes: 'CrossDesk-Setup-x86_64.exe,*.zip,*.tar.gz,SHA256SUMS-release.txt,version.txt,base.txt'
                }
            }
        }
    }
    if (params.PUBLISH != false) {
        stage('发布到 GitHub Releases') {
            node('windows-publisher') {
                deleteDir()
                unstash 'release'
                sh 'bash /opt/publish.sh'
            }
        }
    }
}
